// One moment reads the same on every screen (#201): the production binary on a fresh folder
// of invented records, in a browser set to Los Angeles whatever this machine's zone is.
import { expect, test } from "@playwright/test";
import { execFileSync } from "node:child_process";
import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { removeFolder } from "./folder";

const ROOT = join(import.meta.dirname, "..", "..");
const DAY = 86_400_000;
const ZONE = "America/Los_Angeles";
test.use({ timezoneId: ZONE, locale: "en-US" });

const iso = (ms: number) => new Date(ms).toISOString().slice(0, 19) + "Z";
const part = (at: string | number, options: Intl.DateTimeFormatOptions) =>
  new Date(at).toLocaleString("en-GB", { timeZone: ZONE, ...options });
const day = (at: string) => {
  const year = part(at, { year: "numeric" });
  const on = part(at, { day: "numeric" }) + " " + part(at, { month: "short" });
  return year === part(Date.now(), { year: "numeric" }) ? on : on + " " + year;
};
const moment = (at: string) =>
  [part(at, { weekday: "short" }), day(at), part(at, { hour: "2-digit", minute: "2-digit" })].join(" ");

test("one record has the same local time on Today, the card, the map and the Ledger", async ({ page }) => {
  test.setTimeout(240_000);
  const data = mkdtempSync(join(tmpdir(), "rehearsal-times-"));
  const cli = (args: string[], input?: string) =>
    execFileSync(join(ROOT, "target/debug/rehearsal"), ["--data", data, ...args], { encoding: "utf8", input });
  const interview = (...answers: string[]) => cli(["intake"], [...answers, "yes", ""].join("\n"));
  const maya = "maya@example.org";
  const message = (native_id: string, source_ts: string, subject: string, body_text: string, mine: boolean) => ({
    type: "message", native_id, source_ts, thread_id: native_id, subject, body_text, is_from_self: mine,
    sender_id: mine ? "sam@example.com" : maya, recipients: { to: [mine ? maya : "sam@example.com"], cc: [] },
  });
  try {
    cli(["scope", "add", "demo-mail"]);
    cli(["scope", "allow", "demo-mail", "person", maya]);
    interview("Maya reviews the river survey.", "person", "Maya", "I asked Maya to check the last draft.", "When the draft was ready",
      "Replied that afternoon", maya, "demo-mail");
    interview("Harbor is the dock survey project.", "thing", "Harbor", "work/project", "A milestone slips", "Maya reviews the draft",
      "Will it land on time?", "demo-mail");
    interview("Maya reviews Harbor before publication.", "link", "Reviews", "maya", "harbor", "up", "medium");

    // Today dates an update by when the app read it: hand the message in well inside its minute.
    const left = 60_000 - (Date.now() % 60_000);
    if (left < 30_000) await new Promise((done) => setTimeout(done, left));
    const sent = iso(Date.now());
    // Half past four in the morning in UTC is the evening before in Los Angeles.
    const evening = iso(Math.floor(Date.now() / DAY) * DAY - DAY + 4.5 * 3_600_000);
    cli(["ingest", "--stdin"], JSON.stringify({
      source: "demo-mail", account_id: "sam@example.com",
      records: [
        message("evening", evening, "Site map", "The gauge positions are on the map.", false),
        message("sent", sent, "Section two", "Harbor: the crossing is clear.\nCould you review section two?", true),
      ],
    }));
    const screen = (path: string) => page.goto(new URL(path, page.url()).href);

    await page.goto(cli(["up"]).match(/Open the screens: (\S+)/)![1]);
    await expect(page.getByRole("region", { name: "What changed" })).toContainText("Harbor · " + moment(sent), { timeout: 60_000 });

    await screen("/world/person/maya");
    const card = page.getByRole("region", { name: "Relationship overview" });
    await expect(card).toContainText(`Sent · ${moment(sent)} · demo-mail`);
    await expect(card).toContainText(`Received · ${moment(evening)} · demo-mail`);
    await expect(card).toContainText("Last message " + day(sent));

    await screen("/world?focus=maya");
    const map = page.getByRole("region", { name: "Knowledge map" });
    const detail = map.getByRole("region", { name: "Selected context" });
    await expect(detail).toContainText("Last record " + day(sent), { timeout: 60_000 });
    await detail.getByText("Messages and records", { exact: true }).click();
    await expect(detail.getByRole("group", { name: "Threads" })).toContainText("demo-mail · " + day(evening));
    await map.getByRole("button", { name: "person · Maya" }).click();
    const group = (name: string) => map.getByRole("group", { name: "Attached to Maya" }).getByRole("region", { name, exact: true });
    await group("Records").locator(".km-row", { hasText: "Section two" }).click();
    await expect(detail).toContainText(moment(sent));
    await group("Records").locator(".km-row", { hasText: "Site map" }).click();
    await expect(detail).toContainText(moment(evening));

    // The message opened a forecast that she replies within two days.
    // It is made when the app gets to it, which on a busy machine can be a minute or two later,
    // and falls due within working hours: read the stored due time rather than work it out.
    const rows: { text: string; due: string }[] = JSON.parse(cli(["ledger", "--json"]));
    const due = rows.find((r) => /within two days/.test(r.text))!.due;
    expect(due).toMatch(/^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}Z$/);
    const made: string[] = [];
    for (let m = Date.parse(sent); m <= Date.now() + 60_000; m += 60_000) made.push(moment(iso(m)));
    await group("Open forecasts").locator(".km-row", { hasText: "within two days" }).click();
    await expect(detail).toContainText(new RegExp(`Made (${made.join("|")}) · due ${moment(due)}`));

    await screen("/ledger");
    const forecast = page.locator('[data-panel="ledger.forecasts"]').getByRole("row", { name: /^Maya.*within two days/ });
    await expect(forecast.getByRole("cell").nth(2)).toHaveText(moment(due));
    await expect(page.locator('[data-panel="ledger.tiles"]')).toContainText("next due " + moment(due));
  } finally {
    cli(["down"]);
    removeFolder(data);
  }
});
