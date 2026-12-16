// #185. The owner's calendar, a second address marked as yours and a mailing list
// alongside six people. No connector or model is needed for these invented pages.
import { expect, test } from "@playwright/test";
import { execFileSync } from "node:child_process";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

test("review people by kind and decide on a one-way address separately", async ({ page }) => {
  test.setTimeout(120_000);
  const data = mkdtempSync(join(tmpdir(), "rehearsal-proposals-"));
  const cli = (args: string[], input?: string) =>
    execFileSync(join(import.meta.dirname, "../../target/debug/rehearsal"), ["--data", data, ...args], { encoding: "utf8", input });
  const account = "sam@example.com", alias = "sam.work@example.com", list = "team@example.org";
  const people = ["maya", "dan", "tomas", "ann", "rae", "cal"].map((name) => name + "@example.org");
  const at = (n: number) => new Date(Date.UTC(2026, 8, 1, 10, n)).toISOString().slice(0, 19) + "Z";
  const message = (n: number, sender: string, to = account) => ({
    type: "message", native_id: String(n), source_ts: at(n), sender_id: sender,
    is_from_self: to !== account, recipients: { to: [to] }, body_text: "Field note " + n,
  });
  const ingest = (source: string, records: unknown[]) => {
    cli(["scope", "add", source]);
    cli(["scope", "allow", source, "all"]);
    const receipt = JSON.parse(cli(["ingest", "--stdin"], JSON.stringify({ source, account_id: account, records })));
    expect(receipt.stored.filter((r: { outcome: string }) => r.outcome === "added")).toHaveLength(records.length);
  };
  const found = page.locator('[data-panel="world.found"]');
  const button = (name: string) => found.getByRole("button", { name, exact: true });
  const nodes = async () => (await (await page.request.get(new URL("/view/world", page.url()).href)).json()).panels.graph.data.nodes;
  try {
    ingest("mail", [
      ...Array.from({ length: 21 }, (_, n) => message(n, people[n % 3])),
      ...Array.from({ length: 6 }, (_, n) => message(21 + n, alias, list)),
      message(27, "no-reply@example.org"), message(28, "no-reply@example.org"),
    ]);
    ingest("chat", [
      message(0, alias.toUpperCase()), message(1, alias),
      ...Array.from({ length: 24 }, (_, n) => ({ ...message(30 + n, people[3 + n % 3]), channel_id: "C-harbor" })),
    ]);
    ingest("calendar", Array.from({ length: 7 }, (_, n) => ({
      type: "event", native_id: "sync-" + n, source_ts: at(n), start: at(60 + n),
      organiser: account.toUpperCase(), title: "Harbor sync " + n,
    })));
    await page.goto(cli(["up"]).match(/Open the screens: (\S+)/)![1]);
    await page.goto(new URL("/world", page.url()).href);
    await expect(button("Add")).toHaveCount(6);
    for (const address of people) await expect(found).toContainText(address);
    await expect(found).not.toContainText(/sam|no-reply/i);
    await expect(found).toContainText("Only receives your messages. A list or a group?");
    await expect(button("Add as team")).toHaveCount(1);

    await button("Add all").click();
    const review = found.getByRole("region", { name: "Review 6 people" });
    for (const address of people) await expect(review).toContainText(address);
    await expect(review).not.toContainText(list);
    await button("Cancel").click();
    expect(await nodes()).toEqual([]);
    await button("Add all").click();
    await button("Confirm add").click();
    await expect(review).toHaveCount(0);
    await expect(button("Add")).toHaveCount(0);
    const added = await nodes();
    expect(added).toHaveLength(6);
    for (const [index, name] of people.entries()) {
      expect(added).toContainEqual(expect.objectContaining({
        name, kind: "person", totals: expect.objectContaining({ records: index < 3 ? 7 : 8 }),
      }));
    }

    // A second batch can be ignored without ignoring the held address.
    ingest("letters", [message(80, "jo"), message(81, "jo"), message(82, "lee"), message(83, "lee")]);
    await page.setViewportSize({ width: 375, height: 800 });
    await page.reload();
    await button("Ignore all").click();
    const ignore = found.getByRole("region", { name: "Review 2 people" });
    await expect(ignore).toBeVisible();
    await button("Confirm ignore").click();
    await expect(ignore).toHaveCount(0);
    await expect(button("Ignore all")).toHaveCount(0);
    await page.reload();
    await expect(button("Add as team")).toBeVisible();
    await expect(button("Add")).toHaveCount(0);
    await expect(found).not.toContainText("C-harbor");
    await button("Add as team").click();
    await expect(button("Add as team")).toHaveCount(0);
    // A team can be known by its channel (#197), so the one in the chat is now offered to it.
    const channel = found.getByRole("combobox", { name: "Chat channel belongs to" });
    await expect(channel.locator("option")).toHaveText(["Choose a person, project or thing", list + " · team"]);
    const team = async () => (await nodes()).find((n: { name: string }) => n.name === list);
    expect(await nodes()).toHaveLength(7);
    expect(await team()).toMatchObject({ kind: "team", totals: { records: 6 } });
    await channel.selectOption({ index: 1 });
    await button("Confirm chat channel").click();
    await expect(channel).toHaveCount(0);
    expect(await team()).toMatchObject({ totals: { records: 30 } });
  } finally {
    await page.close();
    cli(["down"]);
    rmSync(data, { recursive: true, force: true, maxRetries: 5 });
  }
});
