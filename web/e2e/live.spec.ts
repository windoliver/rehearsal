// The Ledger and Sources screens on real data (package 2.4), served by the app's own
// server from inside its binary. Most tests start the example server `live_screens` on
// a fresh data folder: an invented pack and two invented people, a fixed model (62% that
// Maya replies, 27% that Dan does), one mailbox the app reads by itself, and a clock the
// test moves. The browser gets in by the link `rehearsal up` prints.
import { test as base, expect, type Page } from "@playwright/test";
import { execFileSync, spawn } from "node:child_process";
import { cpSync, existsSync, mkdtempSync, readFileSync } from "node:fs";
import { createServer, request, type IncomingHttpHeaders } from "node:http";
import type { AddressInfo, Socket } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createInterface } from "node:readline";
import { removeFolder } from "./folder";
import { walkTo } from "./walk";

const ROOT = join(import.meta.dirname, "..", "..");
const EXAMPLE = join(ROOT, "target", "debug", "examples", "live_screens");
const FIXTURES = join(ROOT, "crates", "server", "tests", "fixtures");

type Live = { url: string; token: string; data: string };
type Way = Awaited<ReturnType<typeof cuttable>>;

const test = base.extend<{ live: Live; guard: void; way: Way }>({
  live: async ({}, use) => {
    if (!existsSync(EXAMPLE)) throw new Error("build the live server first: cargo build -p server --example live_screens");
    const dir = mkdtempSync(join(tmpdir(), "rehearsal-live-"));
    const data = join(dir, "data");
    const child = spawn(EXAMPLE, [data, FIXTURES], { stdio: ["ignore", "pipe", "inherit"] });
    const exited = new Promise<void>((done) => child.once("exit", () => done()));
    const line = await new Promise<string>((ok, fail) => {
      createInterface({ input: child.stdout! }).once("line", ok);
      child.once("exit", (code) => fail(new Error(`live_screens stopped before it was ready: ${code}`)));
    });
    const [, url, token] = line.split(" ");
    await use({ url, token, data });
    // Our own child, by its process id.
    child.kill("SIGTERM");
    await exited;
    removeFolder(dir);
  },
  baseURL: async ({ live }, use) => use(live.url),
  // A second way in to the server that the test can cut, for the tests that ask for it.
  way: async ({ live }, use) => {
    const way = await cuttable(live.url);
    await use(way);
    await way.close();
  },
  // Nothing leaves 127.0.0.1, and nothing errs in the page.
  guard: [
    async ({ page }, use) => {
      const offsite: string[] = [];
      const errors: string[] = [];
      await page.route("**/*", (route) => {
        const url = new URL(route.request().url());
        if (url.hostname === "127.0.0.1") return route.continue();
        offsite.push(url.href);
        return route.abort("internetdisconnected");
      });
      page.on("pageerror", (e) => errors.push(String(e)));
      await use();
      expect(offsite, "requests that left 127.0.0.1").toEqual([]);
      expect(errors, "errors in the page").toEqual([]);
    },
    { auto: true },
  ],
});

const panel = (page: Page, screen: string, id: string) => page.locator(`[data-panel="${screen}.${id}"]`);
const row = (page: Page, text: RegExp) => panel(page, "ledger", "forecasts").getByRole("row", { name: text });

/** In by the link `up` prints: the token becomes a cookie, and the address loses it. */
async function enter(page: Page, live: Live, path: string, origin = "") {
  await page.goto(`${origin}${path}?token=${live.token}`);
  await expect(page).toHaveURL(new RegExp(`${path}$`));
  await expect(page.locator("main[data-ready='true']")).toBeVisible();
}

/** Mark the page, so a later check can tell it was not reloaded. */
async function mark(page: Page) {
  await page.evaluate(() => ((window as unknown as { kept: boolean }).kept = true));
}

async function stillMarked(page: Page) {
  expect(await page.evaluate(() => (window as unknown as { kept?: boolean }).kept), "the page was reloaded").toBe(true);
}

// #71. Follow the actual link from a clean production start, without the
// example's pack, people, mailbox or clock.
const production = test.extend({
  live: async ({}, use) => {
    const data = mkdtempSync(join(tmpdir(), "rehearsal-first-mail-"));
    const cli = (command: string) => execFileSync(join(ROOT, "target", "debug", "rehearsal"),
      ["--data", data, command], { encoding: "utf8" });
    try {
      const url = cli("up").match(/Open the screens: (\S+)/)![1];
      await use({ url, data, token: new URL(url).searchParams.get("token")! });
    } finally {
      cli("down");
      removeFolder(data);
    }
  },
});

async function chooseMail(page: Page, archive: string) {
  const chooser = page.waitForEvent("filechooser");
  await page.getByRole("button", { name: "Add a source" }).press("Enter");
  await (await chooser).setFiles(join(FIXTURES, "mail", archive));
  await expect(page.locator("[data-note]")).toContainText("2 new records");
  await page.getByRole("link", { name: "Ledger", exact: true }).press("Enter");
}

production("first mail on the production entry link explains missing sender and setup after reload", async ({ page, live }) => {
  await page.goto(live.url);
  await expect(page).not.toHaveURL(/token=/);
  await page.getByRole("link", { name: "Ledger", exact: true }).press("Enter");
  const forecasts = panel(page, "ledger", "forecasts");
  const sources = forecasts.getByRole("link", { name: "Open Sources" });
  await expect(forecasts).toContainText("No messages");
  await sources.press("Enter");
  await chooseMail(page, "first.mbox");
  await expect(forecasts).toContainText("none were recognized as sent by you");
  await page.reload();
  await expect(forecasts).toContainText("none were recognized as sent by you");
  await expect(forecasts).toContainText("next");
  // A new folder holds the people pack, which opens reply forecasts from mail (issue 151).
  await expect(forecasts).not.toContainText("No pack");
  await sources.press("Enter");
  await page.getByLabel("Your email addresses").fill("pat@example.net");
  await chooseMail(page, "mailbox.mbox");
  await expect(forecasts).toContainText("Sent messages recognized");
  await expect(forecasts).toContainText("No recipient");
  await expect(forecasts).not.toContainText("none were recognized");
  await expect(forecasts.getByRole("link", { name: "Open World" })).toHaveAttribute("href", "/world");

  // The same records survive a setup change. Another pack can forecast replies too,
  // but the production folder still has no modeled people.
  cpSync(join(FIXTURES, "packs", "fx"), join(live.data, "packs", "fx"), { recursive: true });
  await page.reload();
  await expect(forecasts).toContainText("No recipient");
  await expect(forecasts).toContainText("World");
  await expect(forecasts).not.toContainText("setup is unavailable");
  await expect(forecasts).not.toContainText(/@|boat|river survey|first\.mbox/i);
  await forecasts.getByRole("link", { name: "Open World" }).press("Enter");
  await expect(panel(page, "world", "intake")).toBeVisible();
});

test("first mail with a reply pack changes from sender guidance to a working forecast", async ({ page, live }) => {
  await enter(page, live, "/sources");
  await chooseMail(page, "mailbox.mbox");
  const forecasts = panel(page, "ledger", "forecasts");
  await expect(forecasts).toContainText("none were recognized as sent by you");
  await expect(forecasts).not.toContainText("Pack setup");
  await forecasts.getByRole("link", { name: "Open Sources" }).press("Enter");
  await page.getByLabel("Your email addresses").fill("other@example.com, sam@example.com");
  await chooseMail(page, "first.mbox");
  await expect(row(page, /^Maya:/)).toContainText("62%");
  await expect(forecasts).toContainText("Waiting for a reply");
  await expect(forecasts).not.toContainText("none were recognized");
  await page.reload();
  await expect(row(page, /^Dan:/)).toContainText("Open");
  await expect(forecasts).toContainText("Waiting for a reply");
  expect((await (await page.request.get("/test/committed")).json()).map((f: { live: boolean }) => f.live)).toEqual([true, true]);
});

test("first mail with only historical forecasts explains why the live Ledger is empty", async ({ page, live }) => {
  await enter(page, live, "/sources");
  expect((await page.request.post("/test/clock?at=2026-12-11T12:00:00Z")).ok()).toBe(true);
  await page.getByLabel("Your email addresses").fill("sam@example.com");
  await chooseMail(page, "first.mbox");
  const forecasts = panel(page, "ledger", "forecasts");
  await expect(forecasts).toHaveAttribute("data-state", "empty");
  await expect(forecasts).toContainText("historical");
  await expect(forecasts).toContainText("backtest");
  await expect(forecasts).not.toContainText(/Maya|Dan|@|river survey|first\.mbox/);
  expect((await (await page.request.get("/test/committed")).json()).map((f: { live: boolean }) => f.live)).toEqual([false, false]);
});

test("done when 1 and 2: forecasts open from one archive and settle from a later one, at the probability committed", async ({ page, live }) => {
  await enter(page, live, "/ledger");
  await expect(panel(page, "ledger", "forecasts")).toHaveAttribute("data-state", "empty");
  await mark(page);

  // Import the archive, as `rehearsal add` does. The screen follows without a reload.
  const added = await page.request.post("/add", {
    data: { path: join(FIXTURES, "mail", "first.mbox"), format: "mbox", source: "mail", me: ["sam@example.com"] },
  });
  expect(added.ok(), await added.text()).toBe(true);
  const maya = row(page, /Maya: replies within a working day/);
  const dan = row(page, /Dan: replies within a working day/);
  await expect(maya).toContainText("62%");
  await expect(maya).toContainText("Open");
  await expect(dan).toContainText("27%");
  await stillMarked(page);

  // The probability on the screen is the one committed.
  const committed = (await (await page.request.get("/test/committed")).json()) as { subject: string; p: number; live: boolean }[];
  expect(committed).toHaveLength(2);
  for (const f of committed) {
    expect(f.live).toBe(true);
    const shown = row(page, new RegExp(`^${f.subject[0].toUpperCase()}${f.subject.slice(1)}:`));
    await expect(shown.locator("td.p").first()).toHaveText(`${Math.round(f.p * 1000) / 10}%`);
  }

  // Three days on, the later archive is dropped on Sources: Maya replied, Dan did not.
  expect((await page.request.post("/test/clock?at=2026-12-10T12:00:00Z")).ok()).toBe(true);
  await panel(page, "ledger", "forecasts").getByRole("link", { name: "Open Sources" }).press("Enter");
  await expect(page.getByRole("heading", { level: 1, name: "Sources" })).toBeVisible();
  await page.getByLabel("An export file to add").setInputFiles(join(FIXTURES, "mail", "later.mbox"));
  await expect(page.getByRole("status").filter({ hasText: "Read later.mbox into mail" })).toContainText("2 new records");
  await expect(panel(page, "sources", "sources").getByRole("row", { name: /^mail Export/ }).locator("td.num")).toHaveText("4");

  await page.getByRole("link", { name: "Ledger" }).click();
  await expect(maya).toContainText("Yes, 2 h");
  await expect(maya).toContainText("62%");
  // Brier, (p − y)²: 62% that came true scores 0.1444; 27% that did not, 0.0729.
  await expect(maya.locator("td[data-score]")).toContainText("0.14");
  await expect(maya.locator("td[data-score]")).toContainText("best baseline 0.25");
  await expect(dan).toContainText("No reply");
  await expect(panel(page, "ledger", "forecasts")).not.toContainText("Waiting for a reply");
  await expect(dan.locator("td[data-score]")).toContainText("0.07");
  // The tile shows what `/view/ledger` says, which is what `rehearsal ledger` prints.
  // #272: named in plain words, the technical name in the note.
  const brier = panel(page, "ledger", "tiles").locator(".tile").filter({ hasText: "How close the forecasts were" });
  await expect(brier.locator("b")).toHaveText("0.109");
  await expect(brier.locator("small")).toHaveText("Better than the simple estimate: global base rate scored 0.250 · Brier score over 2 forecasts with named outcomes, lower is better");
  await expect(panel(page, "ledger", "reliability")).toHaveAttribute("data-state", "filled");
});

test("an earlier reply updates the same forecast in the browser, CSV and CLI", async ({ page, live }) => {
  await enter(page, live, "/ledger");
  const add = async (name: string) => {
    const response = await page.request.post("/add", {
      data: { path: join(FIXTURES, "mail", name), format: "mbox", source: "mail", me: ["sam@example.com"] },
    });
    expect(response.ok(), await response.text()).toBe(true);
  };
  await add("first.mbox");
  expect((await page.request.post("/test/clock?at=2026-12-10T12:00:00Z")).ok()).toBe(true);
  await add("later.mbox");
  const maya = row(page, /^Maya:/);
  await expect(maya).toContainText("Yes, 2 h");
  const tiles = panel(page, "ledger", "tiles");
  const before = await tiles.innerText();

  const drop = async () => {
    const data = readFileSync(join(FIXTURES, "mail", "earlier.mbox"));
    const response = await page.request.post("/drop?name=earlier.mbox", { data });
    expect(response.ok(), await response.text()).toBe(true);
    return (await response.json()).counts.added;
  };
  expect(await drop()).toBe(1);
  await expect(maya.first()).toContainText("Yes, 15 m");
  await expect(maya.first()).toContainText("score unchanged");
  // 62% that came true, (p − y)²: 0.1444, the same before and after the correction.
  await expect(maya.first().locator("[data-score]")).toContainText("0.14");
  await expect(maya.nth(1)).toContainText("Yes, 2 h");
  await expect(maya.nth(1).locator("s")).toHaveText("0.14");
  expect(await tiles.innerText()).toBe(before);
  await expect(panel(page, "ledger", "reliability")).toContainText("2 forecasts");

  const csv = async () => (await page.request.get("/export/ledger.csv")).text();
  const exported = await csv();
  expect(exported).toContain(',correction,yes,"Yes, 15 m",');
  expect(exported).toContain(',superseded,yes,"Yes, 2 h",');
  const cli = execFileSync(join(ROOT, "target", "debug", "rehearsal"), ["--data", live.data, "ledger"], { encoding: "utf8" });
  const lines = cli.split("\n").filter((line) => line.startsWith("Maya:"));
  expect(lines).toHaveLength(2);
  expect(lines[0]).toMatch(/Yes, 15 m.*0\.14.*correction/);
  expect(lines[1]).toMatch(/Yes, 2 h.*0\.14.*superseded/);

  expect(await drop()).toBe(0);
  expect(await csv()).toBe(exported);
});

test("done when 3: Sync now runs one sync and the screen updates without a reload", async ({ page, live }) => {
  await enter(page, live, "/sources");
  const mailbox = panel(page, "sources", "sources").getByRole("row", { name: /^mailbox / });
  await expect(mailbox).toContainText("Not read yet");
  await expect(mailbox.locator("td.num")).toHaveText("0");
  await mark(page);

  await page.getByRole("button", { name: "Sync now" }).click();
  await expect(page.getByRole("status").filter({ hasText: "Synced" })).toHaveText("Synced 1 source: 2 new records.");
  await expect(mailbox).toContainText("Synced");
  await expect(mailbox.locator("td.num")).toHaveText("2");
  await expect(mailbox).toContainText("just now");
  await stillMarked(page);
});

test("the ledger exports its rows as CSV, and its settings link to the server's settings.toml", async ({ page, live }) => {
  await enter(page, live, "/ledger");
  const csv = page.getByRole("link", { name: "Export CSV" });
  await expect(csv).toHaveAttribute("href", "/export/ledger.csv");
  const [download] = await Promise.all([page.waitForEvent("download"), csv.click()]);
  expect(download.suggestedFilename()).toBe("ledger.csv");

  const links = page.locator("[data-settings] a");
  await expect(links.first()).toHaveAttribute("href", /^\/settings\.toml#L\d+$/);
  const settings = await page.request.get("/settings.toml");
  expect(settings.ok()).toBe(true);
  expect(await settings.text()).toContain("[working_hours]");

  // One is changed here, and the page then shows the file's new line.
  await page.getByText("Settings for Ledger").click();
  const change = page.locator("[data-settings] form");
  await change.getByLabel("Change").selectOption("working_hours.start");
  await change.getByLabel("to", { exact: true }).fill("25:00");
  await change.getByRole("button", { name: "Save" }).click();
  await expect(change.getByRole("status")).toContainText("nothing was changed");
  await change.getByLabel("to", { exact: true }).fill("08:15");
  await change.getByRole("button", { name: "Save" }).click();
  await expect(change.getByRole("status")).toHaveText("Saved.");
  await expect(links.filter({ hasText: "working_hours.start" })).toContainText('"08:15"');
  // The longest name of a setting fits a phone.
  await page.setViewportSize({ width: 375, height: 812 });
  await expect(change).toBeVisible();
  expect(await page.evaluate(() => document.documentElement.scrollWidth - innerWidth)).toBeLessThanOrEqual(0);
  expect(await (await page.request.get("/settings.toml")).text()).toContain('start = "08:15"');

  // What decides whether an agent may read your records says so, and is changed here too.
  await page.goto("/sources");
  await page.getByText("Settings for Sources").click();
  await expect(page.locator("[data-settings] p")).toContainText("local keeps your records on this machine");
  await change.getByLabel("to", { exact: true }).fill("hosted");
  await change.getByRole("button", { name: "Save" }).click();
  await expect(change.getByRole("status")).toHaveText("Saved.");
  await expect(links.filter({ hasText: "endpoints.default" })).toContainText('"hosted"');
});

test("served live, no screen shows the example data the screens were built with", async ({ page, live }) => {
  const asked: string[] = [];
  page.on("request", (r) => asked.push(new URL(r.url()).pathname));
  await enter(page, live, "/ledger");
  // Every view is asked of the server, none of the built-in examples, and only the
  // views it fills (issue 54): it serves no sidebar view and no Today yet.
  expect(asked).toContain("/view/ledger");
  expect(asked.filter((p) => p.startsWith("/fixtures/"))).toEqual([]);
  expect(asked).not.toContain("/view/shell");
  // Today is not filled from the store yet (package 4.5): it says so once, and shows
  // no invented situation.
  await page.goto("/today");
  await expect(page.locator("main[data-ready='true']")).toBeVisible();
  await expect(page.locator("main")).toContainText("Not available yet");
  await expect(page.locator("main")).not.toContainText("Atlas");
  expect(asked).not.toContain("/view/today");
  await expect(page.locator(".side")).not.toContainText(/\d/);
  const fixture = await page.request.get("/fixtures/ledger/filled.json");
  expect(fixture.status()).toBe(404);
});

// Issue #55: a view must not miss a change made before its event stream opened, while
// the stream was down, or that the stream fell behind on, and a burst of changes must
// not set off a read for each one.

/** Record what the page's event stream hears, in order, on `window.heard`. */
async function listen(page: Page) {
  await page.addInitScript(() => {
    const w = window as unknown as { heard: string[] };
    w.heard = [];
    const Real = window.EventSource;
    window.EventSource = class extends Real {
      constructor(url: string | URL, init?: EventSourceInit) {
        super(url, init);
        for (const kind of ["hello", "lagged", "add", "drop", "job", "test", "error"]) this.addEventListener(kind, () => w.heard.push(kind));
      }
    };
  });
}

/** How many events of `kind` the page's stream has heard. */
const heard = (page: Page, kind: string) => page.evaluate((k) => (window as unknown as { heard: string[] }).heard.filter((h) => h === k).length, kind);

/** The page's reads of one view, as they are asked. */
function reads(page: Page, view: string): string[] {
  const asked: string[] = [];
  page.on("request", (r) => {
    if (new URL(r.url()).pathname === `/view/${view}`) asked.push(r.url());
  });
  return asked;
}

const first = { path: join(FIXTURES, "mail", "first.mbox"), format: "mbox", source: "mail", me: ["sam@example.com"] };

test("an import between a view's first read and its stream opening shows once the stream greets", async ({ page, live }) => {
  await listen(page);
  // The page's event stream is held before it reaches the server.
  let release!: () => void;
  const held = new Promise<void>((done) => (release = done));
  await page.route("**/events", async (route) => {
    await held;
    await route.fallback();
  });
  const ledger = reads(page, "ledger");
  await enter(page, live, "/ledger");
  await expect(panel(page, "ledger", "forecasts")).toHaveAttribute("data-state", "empty");
  expect(ledger).toHaveLength(1);
  await mark(page);

  // The import lands before the server has a stream to tell.
  const added = await page.request.post("/add", { data: first });
  expect(added.ok(), await added.text()).toBe(true);
  expect(await (await page.request.get("/test/committed")).json()).toHaveLength(2);
  release();
  await expect.poll(() => heard(page, "hello")).toBe(1);

  await expect(row(page, /Maya: replies within a working day/)).toContainText("62%");
  await expect(row(page, /Dan: replies within a working day/)).toContainText("27%");
  await stillMarked(page);
});

/**
 * A second way in to the server, on its own port, that the test can cut: `cut` drops
 * every connection through it at once and refuses new ones until `mend`. Host and
 * Origin are set to the server's own, as its guard asks; cookies are kept per host, so
 * the server's cookie reaches it through either port.
 */
async function cuttable(to: string) {
  const target = new URL(to);
  const sockets = new Set<Socket>();
  let cut = false;
  const proxy = createServer((asked, answer) => {
    const headers: IncomingHttpHeaders = { ...asked.headers, host: target.host };
    if (headers.origin) headers.origin = target.origin;
    const out = request({ host: target.hostname, port: target.port, method: asked.method, path: asked.url, headers }, (back) => {
      answer.writeHead(back.statusCode ?? 502, back.headers);
      back.pipe(answer);
    });
    out.on("error", () => answer.destroy());
    asked.pipe(out);
  });
  proxy.on("connection", (socket: Socket) => {
    if (cut) return socket.destroy();
    sockets.add(socket);
    socket.on("close", () => sockets.delete(socket));
  });
  await new Promise<void>((done) => proxy.listen(0, "127.0.0.1", done));
  return {
    url: `http://127.0.0.1:${(proxy.address() as AddressInfo).port}`,
    cut() {
      cut = true;
      for (const socket of sockets) socket.destroy();
    },
    mend() {
      cut = false;
    },
    close: () => {
      for (const socket of sockets) socket.destroy();
      return new Promise<void>((done) => proxy.close(() => done()));
    },
  };
}

test("a Sources tab that lost its stream shows an import from a second client once it reconnects", async ({ page, live, way, browser }) => {
  await listen(page);
  // This tab reaches the server through a way in the test can cut.
  await enter(page, live, "/sources", way.url);
  await expect.poll(() => heard(page, "hello")).toBe(1);
  const mail = panel(page, "sources", "sources").getByRole("row", { name: /^mail Export/ });
  await expect(panel(page, "sources", "sources")).toHaveAttribute("data-state", "filled");
  await expect(mail).toHaveCount(0);
  await mark(page);

  // The tab's connection drops, its stream with it.
  way.cut();
  await expect.poll(() => heard(page, "error")).toBeGreaterThan(0);

  // A second client, signed in by the same link, drops a file on its own Sources tab.
  const other = await browser.newContext({ baseURL: live.url });
  const offsite: string[] = [];
  await other.route("**/*", (route) => {
    const url = new URL(route.request().url());
    if (url.hostname === "127.0.0.1") return route.continue();
    offsite.push(url.href);
    return route.abort("internetdisconnected");
  });
  const second = await other.newPage();
  await enter(second, live, "/sources");
  await second.getByLabel("An export file to add").setInputFiles(join(FIXTURES, "mail", "first.mbox"));
  await expect(second.getByRole("status").filter({ hasText: "Read first.mbox into mail" })).toContainText("2 new records");
  await expect(panel(second, "sources", "sources").getByRole("row", { name: /^mail Export/ }).locator("td.num")).toHaveText("2");
  await other.close();
  expect(offsite, "requests that left 127.0.0.1").toEqual([]);
  // The first tab missed it.
  expect(await heard(page, "drop")).toBe(0);
  await expect(mail).toHaveCount(0);

  // The way in mends; the tab's stream reconnects by itself, is greeted, and the tab
  // reads again.
  way.mend();
  await expect.poll(() => heard(page, "hello"), { timeout: 15_000 }).toBe(2);
  await expect(mail.locator("td.num")).toHaveText("2");
  await stillMarked(page);
});

test("a stream that falls behind says so, and the view reads again", async ({ page, live }) => {
  await listen(page);
  await enter(page, live, "/ledger");
  await expect.poll(() => heard(page, "hello")).toBe(1);
  await expect(panel(page, "ledger", "forecasts")).toHaveAttribute("data-state", "empty");
  await mark(page);

  // The import and its `add`, then more events than the stream holds, all before the
  // stream sends one: it loses the `add`.
  const added = await page.request.post("/test/add?then=300", { data: first });
  expect(added.ok(), await added.text()).toBe(true);
  await expect.poll(() => heard(page, "test")).toBe(256);
  expect(await heard(page, "add")).toBe(0);
  expect(await heard(page, "lagged")).toBe(1);

  await expect(row(page, /Maya: replies within a working day/)).toContainText("62%");
  await expect(row(page, /Dan: replies within a working day/)).toContainText("27%");
  await stillMarked(page);
});

test("a burst of changes reads a view one at a time and ends on the latest; a view that is gone reads no more", async ({ page, live }) => {
  await listen(page);
  await enter(page, live, "/ledger");
  await expect.poll(() => heard(page, "hello")).toBe(1);
  await expect(panel(page, "ledger", "forecasts")).toHaveAttribute("data-state", "empty");
  await mark(page);

  // From here each read of Ledger answers with what the store held when it was asked,
  // but only once the test lets it.
  let open = 0;
  let most = 0;
  let asked = 0;
  let release!: () => void;
  let held = new Promise<void>((done) => (release = done));
  await page.route((url) => url.pathname === "/view/ledger", async (route) => {
    asked += 1;
    open += 1;
    most = Math.max(most, open);
    const answer = await route.fetch();
    await held;
    await route.fulfill({ response: answer });
    open -= 1;
  });

  // Fifty changes: the first sets off a read, held open.
  expect((await page.request.post("/test/events?kind=job&n=50")).ok()).toBe(true);
  await expect.poll(() => heard(page, "job")).toBe(50);
  await expect.poll(() => asked).toBe(1);
  // While it is held, an import lands and is announced.
  const added = await page.request.post("/add", { data: first });
  expect(added.ok(), await added.text()).toBe(true);
  await expect.poll(() => heard(page, "add")).toBe(1);
  expect(asked, "reads asked while one was open").toBe(1);

  // Let reads through: the one held answers from before the import, so one more read
  // follows, and the screen ends on the import.
  release();
  await expect(row(page, /Maya: replies within a working day/)).toContainText("62%");
  await expect(row(page, /Dan: replies within a working day/)).toContainText("27%");
  expect(asked).toBe(2);
  expect(most, "Ledger reads open at once").toBe(1);
  await stillMarked(page);

  // Hold reads again, set one off, and leave Ledger while it is open, with another due.
  held = new Promise<void>((done) => (release = done));
  expect((await page.request.post("/test/events?kind=job&n=2")).ok()).toBe(true);
  await expect.poll(() => asked).toBe(3);
  await page.getByRole("link", { name: "Sources", exact: true }).click();
  await expect(page.getByRole("heading", { level: 1, name: "Sources" })).toBeVisible();
  release();
  await expect.poll(() => open).toBe(0);
  // Changes after leaving: Sources reads them, Ledger does not.
  const sources = reads(page, "sources");
  expect((await page.request.post("/test/events?kind=job&n=3")).ok()).toBe(true);
  await expect.poll(() => heard(page, "job")).toBe(55);
  await expect.poll(() => sources.length).toBeGreaterThan(0);
  await page.waitForTimeout(300);
  expect(asked, "Ledger reads after it was left").toBe(3);
  await stillMarked(page);
});

test("Ledger pages by forecast, keeps the reader in place on sync and reaches both ends by keyboard", async ({ page, live }) => {
  await enter(page, live, "/ledger");
  expect((await page.request.post("/test/history")).ok()).toBe(true);
  const forecasts = panel(page, "ledger", "forecasts");
  const rows = forecasts.locator("tbody tr");
  await expect(rows).toHaveCount(51);
  await expect(rows.first()).toContainText("Reader103:");
  await expect(rows.nth(49)).toContainText("correction");
  await expect(rows.last()).toHaveClass("was");
  const nav = forecasts.getByRole("navigation").first();
  const older = nav.getByRole("button", { name: "Older", exact: true });
  await older.focus();
  await page.keyboard.press("Enter");
  await expect(rows.first()).toContainText("Reader53:");
  await expect(rows.last()).toContainText("Reader4:");
  await expect(older).toBeFocused();
  await mark(page);
  await rows.nth(20).evaluate((r) => r.scrollIntoView({ block: "center" }));
  const y = await page.evaluate(() => window.scrollY);
  expect(y).toBeGreaterThan(400);
  expect((await page.request.post("/test/history?more")).ok()).toBe(true);
  await expect(nav).toContainText("52–101 of 104");
  await expect(rows.first()).toContainText("Reader53:");
  await expect(older).toBeFocused();
  expect(await page.evaluate(() => window.scrollY)).toBe(y);
  // A correction adds height above the reader. The same forecast must stay in view.
  const anchor = row(page, /^Reader33:/);
  const top = () => anchor.evaluate((r) => r.getBoundingClientRect().top);
  const before = await top();
  expect((await page.request.post("/test/history?correction")).ok()).toBe(true);
  await expect(rows).toHaveCount(51);
  await expect.poll(top).toBeCloseTo(before, 0);
  await expect(older).toBeFocused();
  await nav.getByRole("button", { name: "Oldest" }).press("Space");
  await expect(rows.last()).toContainText("Reader1:");
  await expect(older).toBeDisabled();
  await nav.getByRole("button", { name: "Newer" }).press("Enter");
  await expect(rows.first()).toContainText("Reader53:");
  await nav.getByRole("button", { name: "Newest" }).press("Enter");
  await expect(rows.first()).toContainText("Reader99999:");
  await stillMarked(page);
});

test("10,000 settled replies keep the live Ledger payload and DOM bounded", async ({ page, live }) => {
  test.setTimeout(180_000);
  // Populating the debug store is outside the measurement.
  const response = await page.request.post("/test/history?benchmark", {
    timeout: 150_000,
    headers: { Authorization: `Bearer ${live.token}` },
  });
  expect(response.ok()).toBe(true);
  const cdp = await page.context().newCDPSession(page);
  await cdp.send("Performance.enable");
  const ledger = page.waitForResponse((r) => new URL(r.url()).pathname === "/view/ledger");
  await enter(page, live, "/ledger");
  const measured = await page.evaluate(async () => {
    await document.fonts.ready;
    await new Promise<void>((done) => requestAnimationFrame(() => requestAnimationFrame(() => done())));
    const view = performance.getEntriesByType("resource").find((r) => r.name.endsWith("/view/ledger")) as PerformanceResourceTiming;
    return {
      elapsedMs: performance.now(),
      afterResponseMs: performance.now() - view.responseEnd,
      elements: document.querySelectorAll("*").length,
      height: document.documentElement.scrollHeight,
      rows: document.querySelectorAll(".led tbody tr").length,
    };
  });
  const metrics = (await cdp.send("Performance.getMetrics")).metrics;
  const heapBytes = metrics.find((m) => m.name === "JSHeapUsedSize")!.value;
  const bytes = (await (await ledger).body()).byteLength;
  console.log("Ledger, 10,000 forecasts", { ...measured, bytes, heapBytes });
  expect(measured.rows).toBe(51);
  expect(measured.elements).toBeLessThan(1200);
  expect(bytes).toBeLessThan(32_768);
  await expect(panel(page, "ledger", "tiles")).toContainText("9,999");
  await expect(panel(page, "ledger", "reliability")).toContainText("10,000 forecasts");
  await expect(row(page, /^Reader10000:/)).toBeVisible();
  await page.getByRole("button", { name: "Oldest" }).first().click();
  await expect(row(page, /^Reader1:/)).toBeVisible();
});

production("World keeps a draft apart until confirmed and the card closes edited rows", async ({ page, live }) => {
  await page.goto(live.url);
  await page.getByRole("link", { name: "World", exact: true }).click();
  await page.getByRole("button", { name: "Add something" }).click();
  const intake = panel(page, "world", "intake");
  await intake.getByLabel("Describe").fill("Reviews Aurora releases.");
  await intake.getByLabel("What are you adding").selectOption("person");
  await intake.getByLabel("Name", {exact: true}).fill("Opal");
  await intake.getByLabel(/recent exchange/).fill("I asked for a review.");
  await intake.getByLabel(/going on/).fill("a date slips");
  await intake.getByLabel(/What did they do/).fill("asks for a written plan");
  await intake.getByLabel(/address/).fill("opal@example.test");
  await intake.getByLabel(/evidence/).fill("mail");
  await intake.getByRole("button", {name:"Save draft"}).click();
  await expect(intake.getByRole("button", { name:"Confirm" })).toBeVisible();
  await page.reload();
  await expect(panel(page,"world","graph")).not.toContainText("Opal");
  await intake.getByRole("button", { name:"Confirm" }).click();
  const graph = panel(page, "world", "graph");
  await walkTo(page, "person", "Opal");
  await expect(graph.getByRole("button",{name:/person · Opal/i})).toBeVisible();
  await expect(graph.getByText("assumed",{exact:true}).first()).toBeVisible();
  await graph.getByRole("link", { name: /Opal/ }).first().click();
  const beliefs = panel(page, "entity", "beliefs");
  await expect(beliefs).toContainText("asks for a written plan");
  await beliefs.getByRole("button", {name:"Edit"}).click();
  await beliefs.getByLabel("Then", {exact:true}).fill("asks for a call");
  await beliefs.getByRole("button", {name:"Save"}).click();
  await expect(beliefs).toContainText("asks for a call");
  await page.getByText("Manage card", { exact: true }).click();
  await page.getByRole("button", {name:"Rebuild card"}).click();
  // Said beside the button. The edit above still has its own message at the top.
  await expect(page.locator("details").filter({ hasText: "Manage card" }).getByRole("status")).toContainText(/compared/i);
  await beliefs.getByRole("button", {name:"Delete"}).click();
  await expect(beliefs).toContainText("No beliefs");
  await page.reload();
  await expect(panel(page,"entity","changes")).toContainText("v3");
});

production("World installs a pack from a folder and keeps it after reload", async ({ page, live }) => {
  await page.goto(live.url);
  await page.getByRole("link", { name: "World", exact: true }).click();
  await page.getByRole("button", { name: /Model settings/ }).click();
  const packs = panel(page, "world", "packs");
  await expect(packs).toContainText("people");
  async function choose(path: string) {
    const chooser = page.waitForEvent("filechooser");
    await packs.getByRole("button", { name: "Add a pack" }).press("Enter");
    await (await chooser).setFiles(path);
  }
  await choose(join(FIXTURES, "plan"));
  await expect(packs.getByRole("alert")).toContainText("pack.yaml");
  await choose(join(FIXTURES, "packs", "plan"));
  const row = packs.locator(".klist > div").filter({ hasText: "plan" });
  await expect(row).toContainText("0.1.0");
  await expect(row).toContainText("project");
  await expect(row).toContainText("Runs");
  await expect(panel(page, "world", "kinds")).toContainText("plan/project");
  await page.reload();
  await expect(row).toContainText("Runs");
});
