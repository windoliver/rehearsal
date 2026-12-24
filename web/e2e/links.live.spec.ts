// Links on the map (#168): the production binary on a fresh folder of invented records.
// A link says what it is, how it is known and what is behind it. Filters change what is
// drawn and nothing else, and the address keeps them.
import { expect, test, type Page } from "@playwright/test";
import { execFileSync } from "node:child_process";
import { mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { removeFolder } from "./folder";
import { moreViews } from "./walk";
import { shotTheme } from "./shotTheme";

const ROOT = join(import.meta.dirname, "..", "..");
const day = (at: string | Date) => {
  const d = new Date(at);
  const year = d.getFullYear() === new Date().getFullYear() ? "" : " " + d.getFullYear();
  return d.getDate() + " " + d.toLocaleDateString("en", { month: "short" }) + year;
};

function folder() {
  const data = mkdtempSync(join(tmpdir(), "rehearsal-links-"));
  const cli = (args: string[], input?: string) =>
    execFileSync(join(ROOT, "target/debug/rehearsal"), ["--data", data, ...args], { encoding: "utf8", input });
  return { data, cli, end: () => (cli(["down"]), removeFolder(data)) };
}

/** Someone you added and confirmed. */
const person = (cli: ReturnType<typeof folder>["cli"], name: string, email: string) =>
  cli(["intake"], [name + " works on the river survey.", "person", name, "I asked " + name + " for a date.", "When a date was asked for",
    "Replied that afternoon", email, "demo-mail", "yes", ""].join("\n"));

/** A link you drafted and have not confirmed. */
const draft = (page: Page, input: { name: string; from: string; to: string; answers: [string, string] }) =>
  page.evaluate(async (input) => {
    const body = JSON.stringify({ action: "draft", input: { mode: "link", sentence: "An invented tie.", ...input } });
    const reply = await fetch("/intake", { method: "POST", headers: { "content-type": "application/json" }, body });
    if (!reply.ok) throw new Error(await reply.text());
  }, input);

async function shoot(page: Page, name: string) {
  if (!process.env.AGENT_SHOTS) return;
  await page.evaluate(() => document.fonts.ready);
  for (const theme of ["dark", "light"] as const) {
    await shotTheme(page, theme);
    await page.locator('[data-panel="world.graph"]').screenshot({ path: join(ROOT, `web/shots/live/links-${name}-${theme}.png`) });
  }
}

test("a link says what it is and how it is known, and the filters in the address say which are drawn", async ({ page }) => {
  test.setTimeout(180_000);
  const { cli, end } = folder();
  const at = (days: number) => new Date(Date.now() - days * 86_400_000).toISOString().slice(0, 19) + "Z";
  const [maya, tomas, eli] = ["maya", "tomas", "eli"].map((who) => who + "@example.org");
  const message = (to: string, days: number, subject: string) => ({
    type: "message", native_id: subject + days, source_ts: at(days), thread_id: subject, sender_id: maya, subject,
    body_text: "An invented note about the river.", recipients: { to: ["sam@example.com", to], cc: [] }, is_from_self: false,
  });
  const matched = (...filters: string[]) => JSON.parse(cli(["map", "links", "maya", ...filters, "--json"])).matched as number;
  try {
    cli(["scope", "add", "demo-mail"]);
    for (const who of [maya, tomas, eli]) cli(["scope", "allow", "demo-mail", "person", who]);
    cli(["ingest", "--stdin"], JSON.stringify({
      source: "demo-mail", account_id: "sam@example.com",
      records: [message(tomas, 3, "Boats"), message(tomas, 5, "Oars"), ...[2, 4, 6].map((n) => message(eli, n, "Gauges"))],
    }));
    person(cli, "Maya", maya);
    person(cli, "Tomas", tomas);
    person(cli, "Eli", eli);
    cli(["intake"], ["Cedar is the survey project.", "thing", "Cedar", "work/project", "A milestone slips", "Maya reviews the draft",
      "Will it land on time?", "demo-mail", "yes", ""].join("\n"));
    cli(["intake"], ["Maya reviews what Tomas writes.", "link", "Reviews", "maya", "tomas", "up", "medium", "yes", ""].join("\n"));
    await page.goto(cli(["up"]).match(/Open the screens: (\S+)/)![1]);
    cli(["set", "endpoints.default", "hosted"]);
    await draft(page, { name: "Plans", from: "maya", to: "cedar", answers: ["down", "strong"] });
    // The address keeps the quiet switch (#169) beside the filters.
    await page.goto(new URL("/world?focus=maya&quiet=1", page.url()).href);

    const map = page.getByRole("region", { name: "Knowledge map" });
    const detail = map.getByRole("region", { name: "Selected context" });
    // The link that was chosen, without the others listed under it.
    const chosen = detail.locator(".km-claim[data-known]").first();
    const filters = map.getByRole("group", { name: "Links drawn" });
    const legend = map.getByRole("group", { name: "Legend" });
    const dashes = (known: string) =>
      map.locator(`.km-plane line[data-known="${known}"]`).evaluate((el) => getComputedStyle(el).strokeDasharray);
    const pin = (name: string) => map.locator(".km-pin").and(page.getByRole("button", { name, exact: true }));
    // An expanded entity lists the links around it that are drawn.
    const expand = (name: string) => map.locator(".km-pin[aria-expanded]").filter({ hasText: name }).click();
    const around = (name: string) => map.getByRole("group", { name: "Attached to " + name }).locator('section[aria-label="Links"]');

    // The draft is dashed, and worded as a draft. No record names both its ends.
    await pin("Assumed · Plans · Cedar").focus();
    await page.keyboard.press("Enter");
    await expect(chosen.getByRole("heading", { name: "Maya → Cedar" })).toBeVisible();
    await expect(chosen).toContainText("Plans · Pushes Cedar down. Strength: strong.");
    await expect(chosen).toContainText("Assumed, not confirmed · drafted " + day(new Date()));
    await expect(chosen).toContainText("No record names both.");
    await expect(chosen).not.toContainText("Confirmed by you");
    expect(await dashes("assumed")).not.toBe("none");
    await shoot(page, "draft");
    await expand("Maya");
    await expect(around("Maya").locator(".km-row")).toHaveCount(3);
    await expect(around("Maya").locator(".km-row", { hasText: "Cedar" })).toContainText("Draft · Plans");
    await page.keyboard.press("Escape");

    // A link seen only in records is never worded as a relation. Its line says how much, here
    // where it runs straight down as anywhere else.
    await expect(map.getByRole("button", { name: "Show 1 topic · Eli", exact: true })).toBeVisible();
    await pin("1 shared topic · Eli").click();
    await expect(chosen.getByRole("heading", { name: "Maya ↔ Eli" })).toBeVisible();
    await expect(chosen).toContainText("1 shared topic");
    await expect(chosen).toContainText("No influence is implied, and no simulation reads it.");
    await expect(chosen).toContainText("Seen in records, not confirmed as a relation · since " + day(at(6)));
    await expect(chosen.getByRole("heading", { name: "What both are on" })).toBeVisible();
    // One thread with three messages is one thing they share.
    await expect(chosen.locator(".km-places li")).toHaveText(["GaugesMaya · 3 records · demo-mail · " + day(at(2))]);
    await expect(chosen).not.toContainText("Confirmed by you");
    expect(await dashes("observed")).toBe("none");
    await expect(legend).toHaveText(/Seen in records.*Assumed link/);
    await expect(legend).not.toContainText("Confirmed link");

    // Hide what was only seen. The confirmed link takes its place, solid.
    await moreViews(page);
    await expect(filters).not.toContainText("hidden");
    await filters.getByText("Filter links").click();
    await filters.getByLabel("Seen in records").uncheck();
    await expect(page).toHaveURL(/focus=maya&quiet=1&known=confirmed%2Cassumed$/);
    await expect(filters.getByRole("status")).toHaveText("1 link hidden");
    await expect(legend).toHaveText(/Confirmed link.*Assumed link/);
    await expect(legend).not.toContainText("Seen in records");
    await expect(map.locator('.km-plane line[data-known="observed"]')).toHaveCount(0);
    await expect(map.locator(".km-pin", { hasText: "Eli" })).toHaveCount(0);
    await expand("Maya");
    await expect(around("Maya").locator("header span")).toHaveText("2");
    await expect(around("Maya").locator(".km-row")).toHaveCount(2);
    await expect(around("Maya")).not.toContainText("Eli");
    await page.keyboard.press("Escape");
    expect(await dashes("confirmed")).toBe("none");
    await pin("Reviews · Tomas").click();
    await expect(chosen).toContainText("Reviews · Pushes Tomas up. Strength: medium.");
    await expect(chosen).toContainText("Confirmed by you · since " + day(new Date()));
    // Two threads, with a message in each.
    await expect(chosen).toContainText("2 shared topics");
    await expect(chosen.locator(".km-places li")).toHaveText([3, 5].map((n) => (n === 3 ? "Boats" : "Oars") + "Maya · demo-mail · " + day(at(n))));
    await shoot(page, "filtered");

    // The address keeps the filters through a reload and a walk to the other end.
    await page.reload();
    await expect(filters.getByRole("status")).toHaveText("1 link hidden");
    await pin("Reviews · Tomas").click();
    await detail.getByRole("button", { name: "Show Tomas" }).click();
    await expect(page).toHaveURL(/focus=tomas&quiet=1&known=confirmed%2Cassumed$/);
    await expect(filters.getByRole("status")).toHaveText("1 link hidden");
    await expect(map.locator('.km-plane line[data-known="confirmed"]')).toHaveCount(1);
    // Maya, expanded from Tomas's map, is read with the same filters.
    await expand("Maya");
    await expect(around("Maya").locator(".km-row")).toHaveCount(2);
    await expect(around("Maya")).not.toContainText("Eli");
    await page.keyboard.press("Escape");

    // The other filters, each with the count the terminal gives.
    const total = matched();
    expect(total).toBe(3);
    await filters.getByText("Filter links").click();
    await filters.getByRole("button", { name: "Reset" }).click();
    await expect(page).toHaveURL(/focus=tomas&quiet=1$/);
    await filters.getByLabel("Least strength").selectOption({ label: "Strong" });
    await expect(filters.getByRole("status")).toHaveText(`${total - matched("--strength", "strong")} links hidden`);
    await filters.getByRole("button", { name: "Reset" }).click();
    await filters.getByLabel("Kind of link").selectOption({ label: "Reviews" });
    await expect(filters.getByRole("status")).toHaveText(`${total - matched("--relation", "Reviews")} links hidden`);
    await filters.getByRole("button", { name: "Reset" }).click();
    await filters.getByLabel("Only what touches").selectOption({ label: "Eli" });
    await expect(page).toHaveURL(/touches=eli$/);
    await expect(filters.getByRole("status")).toHaveText("2 links hidden");
    await expect(map.locator(".km-plane line[data-known]")).toHaveCount(0);
    await page.setViewportSize({ width: 360, height: 810 });
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(360);
  } finally {
    end();
  }
});

test("in a group a draft is dashed and a filter moves nothing, and a link opens by keyboard", async ({ page }) => {
  const { data, cli, end } = folder();
  const thing = (name: string) => ({ mode: "thing", kind: "relay", name, sentence: name + " in the invented survey.",
    event: "Reports", dependencies: "Weather", prediction: "Will it report?", source: "Site log" });
  try {
    const file = join(data, "world.json");
    writeFileSync(file, JSON.stringify({
      entities: ["North Relay", "South Relay", "West Relay"].map(thing),
      links: [{ from: "west-relay", to: "north-relay", label: "Relays to", direction: "up", strength: "weak", sentence: "It passes the signal on." }],
    }));
    cli(["intake", "import", file, "--apply"]);
    await page.goto(cli(["up"]).match(/Open the screens: (\S+)/)![1]);
    await draft(page, { name: "Backs up", from: "north-relay", to: "south-relay", answers: ["up", "strong"] });
    await page.goto(new URL("/world?group=yours%2Frelay", page.url()).href);

    const graph = page.locator('[data-panel="world.graph"]');
    const filters = graph.getByRole("group", { name: "Links drawn" });
    const legend = graph.getByRole("group", { name: "Legend" });
    const board = graph.getByRole("region", { name: "relay", exact: true });
    const line = (known: string) => board.locator(`svg path[data-known="${known}"]`);
    const dashes = (known: string) => line(known).evaluate((el) => getComputedStyle(el).strokeDasharray);
    const places = () => board.locator("[data-node]").evaluateAll((all) => all.map((n) => [n.getAttribute("data-node"), n.getAttribute("style")]));

    expect(await dashes("confirmed")).toBe("none");
    expect(await dashes("assumed")).not.toBe("none");
    await expect(legend).toHaveText(/Assumed, not scored yet.*Confirmed link.*Assumed link/);
    await expect(legend).not.toContainText(/Seen in records|Scored or exact|Decision/);
    await expect(graph.locator(".relation-list")).toContainText(/North Relay → South Relay · Backs up.* · assumed, not confirmed/);
    await shoot(page, "group");

    const before = await places();
    expect(before).toHaveLength(3);
    await moreViews(page);
    await filters.getByText("Filter links").click();
    await filters.getByLabel("Assumed").uncheck();
    await expect(filters.getByRole("status")).toHaveText("1 link hidden");
    await expect(line("assumed")).toHaveCount(0);
    await expect(line("confirmed")).toHaveCount(1);
    await expect(legend).not.toContainText("Assumed link");
    await expect(page.locator("main")).toContainText("1 modelled link");
    expect(await places()).toEqual(before);
    await filters.getByLabel("Confirmed by you").uncheck();
    await expect(filters.getByRole("status")).toHaveText("2 links hidden");
    // The last one stays on: an empty choice in the address would mean every link.
    await expect(filters.getByLabel("Seen in records")).toBeDisabled();
    expect(await places()).toEqual(before);

    // Every level keeps the filters, and a step up or down changes none.
    await board.getByRole("link", { name: "North Relay", exact: true }).press("Enter");
    await expect(page).toHaveURL(/focus=north-relay&open=1&known=observed$/);
    await expect(filters.getByRole("status")).toHaveText("2 links hidden");
    const row = graph.getByRole("group", { name: "Attached to North Relay" }).locator(".km-row", { hasText: "South Relay" });
    await expect(row).toHaveCount(0);
    await graph.getByRole("navigation", { name: "Breadcrumb" }).getByRole("link", { name: "Map" }).click();
    await expect(page).toHaveURL(/\/world\?known=observed$/);
    await expect(filters.getByRole("status")).toHaveText("2 links hidden");
    await filters.getByRole("button", { name: "Reset" }).click();
    await expect(page).toHaveURL(/\/world$/);

    // A link of an entity opens by keyboard. Three things are drawn by name, with no group (#265).
    await graph.getByRole("region", { name: "Map", exact: true }).getByRole("link", { name: "North Relay", exact: true }).press("Enter");
    const open = graph.getByRole("region", { name: "Selected context" });
    await row.press("Enter");
    await expect(open).toContainText("Backs up · Pushes South Relay up. Strength: strong.");
    await expect(open).toContainText("Assumed, not confirmed · drafted " + day(new Date()));
    await expect(open).toContainText("No record names both.");
    await graph.getByRole("group", { name: "Attached to North Relay" }).locator(".km-row", { hasText: "West Relay" }).press(" ");
    await expect(open).toContainText("Confirmed by you · since ");
  } finally {
    end();
  }
});

// The map of a small world was names on a board. No line went to you, a line did not say
// what it stood for, and a person did not say what is between you.
test("a small world has you in the middle, and a line or a person shows what is behind it", async ({ page }) => {
  const { cli, end } = folder();
  const [sam, maya, tomas] = ["sam@example.com", "maya@example.org", "tomas@example.org"];
  const now = new Date().toISOString().slice(0, 19) + "Z";
  const mail = (daysAgo: number, from: string, to: string[], subject: string, body_text: string) => ({
    type: "message", native_id: "m" + daysAgo, source_ts: new Date(Date.now() - daysAgo * 86_400_000).toISOString().slice(0, 19) + "Z",
    thread_id: subject, sender_id: from, subject, body_text, recipients: { to, cc: [] }, is_from_self: from === sam,
  });
  try {
    cli(["scope", "add", "demo-mail"]);
    for (const who of [maya, tomas]) cli(["scope", "allow", "demo-mail", "person", who]);
    cli(["ingest", "--stdin"], JSON.stringify({
      source: "demo-mail", account_id: sam, cursor: { position: now, watermark: now },
      records: [
        mail(6, maya, [sam], "River notes", "The notes are in the shared folder."),
        mail(5, sam, [maya], "River notes", "Thank you, I have them."),
        mail(4, maya, [sam, tomas], "Weekly survey", "The agenda is below."),
        mail(3, tomas, [sam], "Boats", "All six boats are back."),
      ],
    }));
    person(cli, "Maya", maya);
    person(cli, "Tomas", tomas);
    await page.goto(cli(["up"]).match(/Open the screens: (\S+)/)![1]);
    await page.goto(new URL("/world", page.url()).href);

    const board = page.getByRole("region", { name: "Map", exact: true });
    const context = page.getByRole("region", { name: "Selected context" });
    await expect(board.getByRole("button", { name: "You", exact: true })).toBeVisible();
    // Each line says on the board what it stands for, and the list beside it says it in full.
    const between = board.getByRole("button", { name: "Maya ↔ Tomas · Weekly survey" });
    const withTomas = board.getByRole("button", { name: "You ↔ Tomas · 1 message" });
    await expect(board.getByRole("button", { name: "You ↔ Maya · 3 messages" })).toHaveText("3 messages");
    await expect(withTomas).toHaveText("1 message");
    await expect(between).toHaveText("Weekly survey");
    await expect(context.getByRole("button", { name: /^Maya ↔ Tomas/ })).toContainText("1 shared topic · “Weekly survey”");
    await shoot(page, "small");

    // A chosen line shows the records behind it, and Escape gives the whole map back.
    await between.click();
    await expect(between).toHaveAttribute("aria-pressed", "true");
    await expect(context).toContainText("What both are on");
    await expect(context).toContainText("Maya · demo-mail");
    await withTomas.click();
    await expect(context.getByRole("heading", { name: "You and Tomas" })).toBeVisible();
    await expect(context.locator("blockquote")).toContainText("All six boats are back.");
    await expect(context.locator("blockquote")).toContainText("Tomas wrote last");
    await page.keyboard.press("Escape");
    await expect(context.getByRole("heading", { name: "Who and what is linked" })).toBeVisible();

    // A person says what is between you first, and then who else they are linked to.
    await board.getByRole("link", { name: "Maya", exact: true }).click();
    await context.getByText("Messages and records", { exact: true }).click();
    await expect(context.getByRole("heading", { name: "You and Maya" })).toBeVisible();
    await expect(context).toContainText("1 sent");
    await expect(context).toContainText("2 received");
    await expect(context.locator("blockquote").first()).toContainText("The agenda is below.");
    await expect(context.getByRole("heading", { name: "Maya and others" })).toBeVisible();
    await expect(context).toContainText("1 shared topic · “Weekly survey”");
  } finally {
    end();
  }
});
