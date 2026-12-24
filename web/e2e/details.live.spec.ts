// The details beside the knowledge map (#166): the production binary on a fresh folder of
// invented records. Selecting an entity says if it is active, what is attached and where
// to read more. The map keeps its place, nothing is written, and no address in a record
// is opened.
import { expect, test } from "@playwright/test";
import { execFileSync } from "node:child_process";
import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { removeFolder } from "./folder";
import { shotTheme } from "./shotTheme";

const ROOT = join(import.meta.dirname, "..", "..");
const DAY = 86_400_000;

test("an entity's details say if it is active, what is attached and where to read more, without moving the map", async ({ page }) => {
  test.setTimeout(180_000);
  const data = mkdtempSync(join(tmpdir(), "rehearsal-details-"));
  const cli = (args: string[], input?: string) =>
    execFileSync(join(ROOT, "target/debug/rehearsal"), ["--data", data, ...args], { encoding: "utf8", input });
  const interview = (...answers: string[]) => cli(["intake"], [...answers, "yes", ""].join("\n"));
  const at = (days: number) => new Date(Date.now() - days * DAY).toISOString().slice(0, 19) + "Z";
  const message = (from: string, days: number, subject: string, body_text: string, more = {}) => ({
    type: "message", native_id: subject + days, source_ts: at(days), thread_id: subject, sender_id: from, subject, body_text,
    recipients: { to: ["sam@example.com"], cc: [] }, is_from_self: false, ...more,
  });
  const asked: string[] = [];
  const writes: string[] = [];
  await page.route("**/*", (route) => {
    const url = new URL(route.request().url());
    if (url.hostname === "127.0.0.1") return route.continue();
    asked.push(url.href);
    return route.abort();
  });
  page.on("request", (r) => {
    if (r.method() !== "GET") writes.push(r.url());
  });
  try {
    cli(["scope", "add", "demo-mail"]);
    for (const who of ["maya", "tomas"]) cli(["scope", "allow", "demo-mail", "person", who + "@example.org"]);
    const maya = "maya@example.org";
    cli(["ingest", "--stdin"], JSON.stringify({
      source: "demo-mail", account_id: "sam@example.com",
      records: [
        message(maya, 1, "Section two", "Could you send me the depth readings for section two?"),
        message(maya, 2, "Cedar river survey", "The marked-up draft is at https://docs.example.org/cedar/section-one.", {
          attachments: [{ name: "crossings.csv", media_type: "text/csv", data: Buffer.from("site,depth\nNorth,3\n").toString("base64") }],
        }),
        message(maya, 4, "Site map", "The gauge positions are on https://maps.example.org/cedar?layer=gauges."),
        ...Array.from({ length: 20 }, (_, n) => message(maya, 6 + n, "Cedar river survey", `Field note ${20 - n}: the crossing is clear.`)),
        message("tomas@example.org", 90, "Boat store", "The oars are back in the store."),
      ],
    }));
    interview("Maya reviews the river survey.", "person", "Maya", "I asked Maya to check the last draft.", "When the draft was ready",
      "Replied that afternoon", maya, "demo-mail");
    interview("Tomas looks after the boats.", "person", "Tomas", "I asked Tomas about the oars.", "When the season ended",
      "Put the boats away", "tomas@example.org", "demo-mail");
    interview("Cedar is the river survey project.", "thing", "Cedar", "work/project", "A milestone slips", "Maya reviews the draft",
      "Will it land on time?", "demo-mail");
    interview("Maya reviews Cedar before publication.", "link", "Reviews", "maya", "cedar", "up", "medium");
    cli(["recommend", "Should I ask Maya to review section two today?", "--about", "maya", "--wait", "0"]);

    await page.goto(cli(["up"]).match(/Open the screens: (\S+)/)![1]);
    await page.goto(new URL("/world?focus=maya", page.url()).href);
    const map = page.getByRole("region", { name: "Knowledge map" });
    const detail = map.getByRole("region", { name: "Selected context" });
    const day = (days: number) => {
      const d = new Date(at(days));
      const year = d.getFullYear() === new Date().getFullYear() ? "" : " " + d.getFullYear();
      return d.getDate() + " " + d.toLocaleDateString("en", { month: "short" }) + year;
    };

    await expect(detail).toContainText("person");
    await expect(detail.getByRole("heading", { name: "Maya", exact: true })).toBeVisible();
    await expect(detail).toContainText("Active");
    await expect(detail).toContainText("Last record " + day(1));
    await expect(detail).toContainText("23 records · 1 statement · 1 link · 1 open decision · 1 open request or promise");
    await expect(detail).toContainText(/Ranks 1 of \d+\. 1 open decision\. 1 open request or promise\. .*\d+ records in 30 days\./);
    const key = detail.locator(".km-claim").first();
    await expect(key).toContainText("When the draft was ready → Replied that afternoon");
    await expect(key).toContainText(/assumed Your statement · .* · /);
    await expect(key).toContainText(day(0));
    // What matters comes first. Counts and records wait behind a click.
    await expect(detail.getByRole("region", { name: "Working on" })).toContainText("Not known.");
    await expect(detail.getByRole("region", { name: "What matters to you" })).toContainText("Should I ask Maya to review section two today?");
    const threads = detail.getByRole("group", { name: "Threads" });
    await expect(threads).toHaveCount(0);
    await detail.getByText("Messages and records", { exact: true }).click();
    await expect(threads.getByRole("listitem")).toHaveCount(3);
    await expect(threads.getByRole("listitem").nth(1)).toContainText("Cedar river survey");
    await expect(threads.getByRole("listitem").nth(1)).toContainText(`demo-mail · ${day(2)} · 21 records`);
    await expect(detail.getByRole("group", { name: "Files" })).toContainText("crossings.csv");
    await expect(detail.getByRole("group", { name: "Links" })).toContainText("https://maps.example.org/cedar?layer=gauges");
    await expect(detail.locator('a[href*="example.org"]')).toHaveCount(0);

    // #169. Tomas, a contact, is quiet and not drawn. Cedar has no record, but it was added
    // today: it is drawn.
    const quiet = map.getByRole("switch", { name: "Show quiet ones" });
    await expect(quiet).not.toBeChecked();
    await expect(map).toContainText("1 quiet hidden");
    await expect(map.locator(".relation-list")).toContainText("Maya → Cedar");

    const pins = () => map.locator(".km-pin").evaluateAll((all) => all.map((p) => p.getAttribute("aria-label") + (p as HTMLElement).style.cssText));
    const [place, address] = [await pins(), page.url()];
    const shoot = async (name: string) => {
      if (!process.env.AGENT_SHOTS && !(name === "quiet" && process.env.QUIET_SHOTS)) return;
      await page.evaluate(() => document.fonts.ready);
      for (const theme of ["dark", "light"] as const) {
        await shotTheme(page, theme);
        await map.screenshot({ path: join(ROOT, "web/shots/live/map-" + name + "-" + theme + ".png") });
      }
    };
    await shoot("details");

    const all = detail.getByText("All details", { exact: true });
    await all.focus();
    await page.keyboard.press("Enter");
    await expect(detail).toContainText("Records · 23");
    await expect(detail).toContainText("→ Cedar · Reviews · up medium");
    await expect(detail).toContainText("Confirmed by you · since " + day(0));
    await expect(detail).toContainText("Maya · demo-mail · " + day(1));
    await expect(detail).not.toContainText("Maya · demo-mail · " + day(25));
    // What her kind declares: what a record shows, and what none shows yet.
    await expect(detail.getByRole("listitem").filter({ hasText: /^Asked you · 1/ }).first()).toContainText("last " + day(1));
    await expect(detail).toContainText("Load · not known yet");
    await all.evaluate((el) => el.scrollIntoView({ block: "start" }));
    await shoot("all-details");
    await detail.getByRole("button", { name: "Next records" }).click();
    await expect(detail).toContainText("2 / 2");
    await expect(detail).toContainText("Maya · demo-mail · " + day(25));
    await expect(detail).not.toContainText("Maya · demo-mail · " + day(1));
    expect(await pins()).toEqual(place);

    // Cedar is on Maya's map. Its details open beside it and the map stays on Maya.
    await map.getByRole("button", { name: /^Reviews · Cedar/ }).click();
    const cedar = detail.getByRole("region", { name: "About Cedar" });
    await expect(cedar.locator(".km-state")).toContainText("Active");
    await expect(cedar).toContainText("No record yet");
    await expect(cedar).toContainText("1 statement · 1 link");
    await expect(cedar).toContainText("No record names a thread, file or link.");
    await expect(detail.getByRole("link", { name: "Open Cedar’s card ↗" })).toHaveAttribute("href", "/world/project/cedar");
    // Choosing it also expands it in place (#165). Folded again, the map is as it was.
    await page.keyboard.press("Escape");
    expect(await pins()).toEqual(place);
    expect(page.url()).toBe(address);

    await map.getByRole("searchbox").fill("Tomas");
    await expect(map.getByRole("button", { name: "Show Tomas" })).toContainText("Quiet since " + day(90));
    await map.getByRole("button", { name: "Show Tomas" }).click();
    await expect(detail.locator(".km-state")).toHaveText(`Quiet since ${day(90)}Last record ${day(90)}`);
    await expect(quiet).toBeChecked();
    // Hidden again, Tomas gives way to the rest of his group (#164).
    await quiet.click();
    const group = map.getByRole("group", { name: "person", exact: true });
    await expect(group.getByRole("link", { name: "Maya", exact: true })).toBeVisible();
    await expect(group).not.toContainText("Tomas");
    await page.goBack();
    await expect(detail.locator(".km-state")).toContainText("Quiet since " + day(90));
    await page.setViewportSize({ width: 360, height: 810 });
    await detail.getByText("All details", { exact: true }).click();
    await expect(detail).toContainText("Records · 1");
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(360);
    await page.setViewportSize({ width: 1280, height: 720 });

    // A contact in My connections has the same details.
    await page.goto(new URL("/world?me", page.url()).href);
    const tomas = map.getByRole("button", { name: /Messages · Tomas/ });
    await expect(map).toContainText("1 quiet hidden");
    await expect(tomas).toHaveCount(0);
    await quiet.click();
    await expect(tomas).toContainText("Quiet since " + day(90));
    await expect(tomas.locator(".km-dot")).toHaveCSS("opacity", "0.5");
    await tomas.click();
    await expect(detail.getByRole("region", { name: "About Tomas" })).toContainText("Quiet since " + day(90));
    await shoot("quiet");
    await quiet.click();
    await expect(tomas).toHaveCount(0);
    await map.getByRole("button", { name: /Messages · Maya/ }).click();
    await expect(detail.getByRole("region", { name: "About Maya" })).toContainText("Last record " + day(1));
    expect(asked).toEqual([]);
    expect(writes).toEqual([]);

    // Five key statements at most, and every one of them under All details.
    for (const then of ["asks for the date in writing", "replies within one day", "sends notes in the margin", "asks for one section at a time", "sends a short list"])
      await page.evaluate(async (then) => {
        const body = JSON.stringify({ action: "observe", entity: "maya", when: "a draft is long", then, both: true });
        const reply = await fetch("/intake", { method: "POST", headers: { "content-type": "application/json" }, body });
        if (!reply.ok) throw new Error(await reply.text());
      }, then);
    await page.goto(new URL("/world?focus=maya", page.url()).href);
    await expect(detail).toContainText("5 of 6, most confident first");
    await expect(detail.locator(".km-claim")).toHaveCount(5);
    await detail.getByText("All details", { exact: true }).click();
    await expect(detail).toContainText("Statements · 6");
    await expect(detail.locator(".km-claim")).toHaveCount(5 + 6);

    // A link you confirmed can be taken back on her card, and it leaves the map with it.
    await page.goto(new URL("/world/person/maya", page.url()).href);
    const card = page.getByRole("region", { name: "Relationship overview" });
    await card.getByText("Review connections").click();
    await card.getByRole("button", { name: "Remove Reviews → Cedar" }).click();
    await expect(page.locator("main")).toContainText("Connection removed. Earlier runs keep their original assumptions.");
    await expect(card.getByText("Review connections")).toHaveCount(0);
    await page.goto(new URL("/world?focus=maya", page.url()).href);
    await expect(detail).toContainText("6 statements");
    await expect(map).not.toContainText("Reviews");
  } finally {
    cli(["down"]);
    removeFolder(data);
  }
});
