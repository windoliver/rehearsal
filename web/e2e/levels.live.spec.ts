// The map in levels (#164): the production binary on 500 invented entities with 2,000
// links. World opens on every group. A group opens its entities, and an entity its details.
// Escape, the background, the breadcrumb and Back go up again. Adding one entity moves no
// other. Each test leaves the world as the next one expects it, so they run as one list.
import { expect, test, type Locator, type Page } from "@playwright/test";
import { execFileSync } from "node:child_process";
import { mkdirSync, mkdtempSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { removeFolder } from "./folder";
import { moreViews } from "./walk";
import { shotTheme } from "./shotTheme";

const ROOT = join(import.meta.dirname, "..", "..");
const DAY = 24 * 3_600_000;
const ME = "sam@example.com";
// Each group with how many it holds. 500 in all. One read of the folder adds them by id, so
// the groups stand in this order.
const GROUPS: [kind: string, many: number, first: string[], last: string[]][] = [
  ["boat", 20, ["Heron", "Otter", "Swift", "Plover", "Wren"], ["One", "Two", "Three", "Four"]],
  ["person", 160, ["Maya", "Dan", "Tomas", "Eli", "Priya", "Noor", "Lena", "Ravi", "Ines", "Jonas"], ["Reed", "Marsh", "Holt", "Lind", "Vale"]],
  ["project", 190, ["Cedar", "Reed", "Gauge", "North", "Mill", "Orchard", "Quay", "Harbor", "Lantern", "Willow"], ["survey", "bridge", "house", "weir", "footpath"]],
  ["site", 80, ["Upper", "Lower", "East", "West", "Old"], ["field", "dock", "yard", "lock", "pond"]],
  ["team", 50, ["River", "Map", "Boat", "Field", "Night"], ["crew", "desk", "group", "watch"]],
];
const id = (kind: string, n: number) => `${kind}-${String(n).padStart(3, "0")}`;
const ALL = GROUPS.flatMap(([kind, many, first, last]) => Array.from({ length: many }, (_, n) => {
  const round = Math.trunc(n / (first.length * last.length));
  const name = `${first[n % first.length]} ${last[Math.trunc(n / first.length) % last.length]}${round ? " " + (round + 1) : ""}`;
  return { id: id(kind, n), kind, name };
}));

let data: string, home: string;
const cli = (args: string[], input?: string) =>
  execFileSync(join(ROOT, "target/debug/rehearsal"), ["--data", data, ...args], { encoding: "utf8", input });
const put = (name: string, text: string) => writeFileSync(join(data, "kinds", name + ".yaml"), text);

const map = (page: Page) => page.getByRole("region", { name: "Knowledge map" });
const board = (page: Page, name: string) => map(page).getByRole("region", { name, exact: true });
const inside = (page: Page, name: string) => board(page, name).getByRole("group", { name, exact: true }).locator("[data-node]");
const edge = (page: Page) => map(page).getByRole("group", { name: "From other groups" }).locator("[data-node]");
const crumbs = (page: Page) => map(page).getByRole("navigation", { name: "Breadcrumb" });
const bubble = (page: Page, group: string) => board(page, "Map").getByRole("link", { name: new RegExp(`^${group}, `) });

/** Where each is drawn on its board, by name. */
const places = (nodes: Locator): Promise<Record<string, number[]>> => nodes.evaluateAll((all) => Object.fromEntries(all.map((el) => {
  const [box, plane] = [el.getBoundingClientRect(), el.closest(".km-plane")!.getBoundingClientRect()];
  return [el.getAttribute("data-node") ?? el.getAttribute("data-group"), [box.x + box.width / 2 - plane.x, box.y + box.height / 2 - plane.y].map(Math.round)];
})));

/** Marks and names on the board that cover one another. */
const overlaps = (page: Page) => map(page).locator(".km-plane").evaluate((plane) => {
  const boxes = [...plane.querySelectorAll(".ml-dot, .ml-label b, .ml-size, .ml-name b")].map((el) => [el.textContent + " " + el.className, el.getBoundingClientRect()] as const);
  return boxes.flatMap(([a, p], i) => boxes.slice(i + 1).flatMap(([b, q]) =>
    p.left < q.right - 1 && q.left < p.right - 1 && p.top < q.bottom - 1 && q.top < p.bottom - 1 ? [a + " / " + b] : []));
});

/** Each link that touches the mark or the label of an item it does not join (issue 328). */
const strays = (page: Page) => map(page).locator(".km-plane").evaluate((plane) => {
  const items = [...plane.querySelectorAll<HTMLElement>("[data-node]")].map((el) => {
    const [mark, label] = [el.querySelector(".ml-dot")!.getBoundingClientRect(), el.querySelector(".ml-label")!.getBoundingClientRect()];
    return { name: el.dataset.node!, x: mark.x + mark.width / 2, y: mark.y + mark.height / 2, radius: mark.width / 2, label };
  });
  const out: string[] = [];
  let links = 0;
  for (const path of plane.querySelectorAll<SVGPathElement>(".km-plane > svg path")) {
    const toScreen = path.getScreenCTM()!;
    for (const d of path.getAttribute("d")!.split(/(?=M)/)) {
      const one = document.createElementNS("http://www.w3.org/2000/svg", "path");
      one.setAttribute("d", d);
      const length = one.getTotalLength();
      const line = Array.from({ length: 401 }, (_, n) => one.getPointAtLength((length * n) / 400).matrixTransform(toScreen));
      const nearest = (p: DOMPoint) => [...items].sort((a, b) => Math.hypot(a.x - p.x, a.y - p.y) - Math.hypot(b.x - p.x, b.y - p.y))[0];
      const ends = [nearest(line[0]), nearest(line.at(-1)!)];
      links++;
      for (const item of items) {
        const { label } = item;
        if (!ends.includes(item) && line.some((p) => Math.hypot(p.x - item.x, p.y - item.y) < item.radius || (p.x > label.left && p.x < label.right && p.y > label.top && p.y < label.bottom)))
          out.push(`${ends.map((e) => e.name).join(" to ")} touches ${item.name}`);
      }
    }
  }
  return links ? out : ["no link is drawn"];
});

/** A click, until `count` of `what` are drawn and the browser has painted them. */
const timed = (target: Locator, what: string, count: number) => target.evaluate((el, [what, count]) => new Promise<number>((done) => {
  const start = performance.now();
  const look = () => document.querySelectorAll(what as string).length === count
    ? requestAnimationFrame(() => setTimeout(() => done(Math.round(performance.now() - start))))
    : requestAnimationFrame(look);
  (el as HTMLElement).click();
  look();
}), [what, count] as const);

test.describe.configure({ mode: "serial" });

test.beforeAll(async () => {
  test.setTimeout(240_000);
  data = mkdtempSync(join(tmpdir(), "rehearsal-levels-"));
  cli(["scope", "add", "demo-mail"]);
  const people = ALL.filter((e) => e.kind === "person");
  const address = (e: { id: string }) => e.id + "@example.org";
  for (const p of people.slice(0, 60)) cli(["scope", "allow", "demo-mail", "person", address(p)]);
  mkdirSync(join(data, "kinds"), { recursive: true });
  for (const [kind] of GROUPS) if (kind !== "person") put("kind-" + kind, `kind: ${kind}\nabout: An invented ${kind}, such as ${ALL.find((e) => e.kind === kind)!.name}\n`);
  // Four links each: two in its own group, and two anywhere.
  let seed = 7;
  const pick = (from: typeof ALL, not: string[]) => {
    for (;;) {
      seed = (seed * 1_103_515_245 + 12_345) % 2_147_483_648;
      const one = from[Math.trunc(seed / 65_536) % from.length];
      if (!not.includes(one.id)) return one.id;
    }
  };
  for (const e of ALL) {
    const own = ALL.filter((other) => other.kind === e.kind);
    const to = [e.id];
    for (const from of [own, own, ALL, ALL]) to.push(pick(from, to));
    const links = to.slice(1).map((other, n) => `  - {to: ${other}, label: ${n < 2 ? "Works with" : "Depends on"}, direction: up, strength: ${["strong", "medium", "weak"][n % 3]}, since: 2026-11-01T00:00:00Z}\n`);
    const kind = e.kind === "person" ? "people/person" : "yours/" + e.kind;
    const keys = e.kind === "person" ? `, keys: {email: ${address(e)}}` : "";
    put("at-" + String(ALL.indexOf(e)).padStart(3, "0"), `name: ${e.name}\nentity: {id: ${e.id}, kind: ${kind}${keys}}\nlinks:\n${links.join("")}`);
  }
  // 30 wrote lately, and 30 only long ago, so those are quiet.
  const at = (days: number) => new Date(Date.now() - days * DAY).toISOString().slice(0, 19) + "Z";
  const letters = people.slice(0, 60).flatMap((p, n) => Array.from({ length: n === 0 ? 4 : 1 }, (_, m) => ({
    type: "message", native_id: `m${n}-${m}`, thread_id: `t${n}-${m}`, source_ts: at(n < 30 ? 1 + m : 120), sender_id: address(p), is_from_self: false,
    subject: n === 0 ? ["Gauge readings", "Gauge readings", "Site plan", "Keys"][m] : n === 7 ? "Lantern night rota" : "Cedar survey",
    body_text: "The crossing is clear.", recipients: { to: [ME], cc: [] },
  })));
  cli(["ingest", "--stdin"], JSON.stringify({ source: "demo-mail", account_id: ME, records: letters }));
  home = cli(["up"]).match(/Open the screens: (\S+)/)![1];
});

test.afterAll(() => {
  if (!data) return;
  cli(["down"]);
  removeFolder(data);
});

/** Sign in, and open an address of the map. */
async function open(page: Page, address = "/world") {
  await page.goto(home);
  await page.goto(new URL(address, page.url()).href);
}

test("World opens on every group, and each level says how long it takes to draw", async ({ page }) => {
  test.setTimeout(180_000);
  await page.goto(home);
  const answered = page.waitForResponse((r) => new URL(r.url()).pathname === "/view/world", { timeout: 120_000 });
  await page.goto(new URL("/world", page.url()).href);
  const view = await (await answered).json();
  await expect(board(page, "Map")).toBeVisible({ timeout: 60_000 });
  const graph = view.panels.graph.data;
  expect([graph.nodes.length, graph.links.filter((l: { known: string }) => l.known === "confirmed").length]).toEqual([500, 2000]);

  // 1. One group for each kind with its name and count, and more inside is larger.
  const groups = map(page).locator("[data-group]");
  await expect(groups).toHaveCount(GROUPS.length);
  const sizes: [many: number, width: number][] = [];
  for (const [kind, many] of GROUPS) {
    await expect(bubble(page, kind)).toContainText(String(many));
    await expect(bubble(page, kind)).toContainText(kind);
    sizes.push([many, (await bubble(page, kind).boundingBox())!.width]);
  }
  sizes.sort(([a], [b]) => a - b);
  for (const [n, [, width]] of sizes.entries()) if (n) expect(width).toBeGreaterThan(sizes[n - 1][1]);
  await expect(bubble(page, "person")).toContainText("30 quiet");
  await expect(crumbs(page)).toHaveCount(0);

  // 9. The level in words.
  await expect(board(page, "Map")).toHaveAccessibleDescription(
    "5 groups. boat, 20 inside. person, 160 inside, 30 quiet. project, 190 inside. site, 80 inside. team, 50 inside.");

  // 8. The links between active entities, in words, would be a page of their own. The first
  // few are listed.
  await expect(map(page).locator(".km-links > span")).toHaveCount(graph.caps.results);
  await expect(map(page).getByRole("button", { name: /^Show all 1,\d{3} links$/ })).toBeVisible();

  // 8. Draw each level, and say how long it took.
  const times: Record<string, number> = {};
  times.group = await timed(bubble(page, "project"), "[data-node]:not([data-outside])", 24);
  await expect(board(page, "project")).toContainText("24 of 190 inside");
  times.whole = await timed(board(page, "project").getByRole("link", { name: "Show all 190" }), "[data-node]:not([data-outside])", 190);
  await page.goBack();
  await expect(inside(page, "project")).toHaveCount(24);
  times.entity = await timed(inside(page, "project").first(), ".km-ring", 1);
  await page.keyboard.press("Escape");
  await expect(inside(page, "project")).toHaveCount(24);
  await page.keyboard.press("Escape");
  await expect(board(page, "Map")).toBeVisible();
  await page.reload();
  await expect(board(page, "Map")).toBeVisible({ timeout: 60_000 });
  const [read, load] = await page.evaluate(() => {
    const [world] = performance.getEntriesByType("resource").filter((e) => new URL(e.name).pathname === "/view/world");
    return [Math.round(world.duration), Math.round(performance.now())];
  });
  console.log("draw times in ms, 500 entities and 2,000 links:", JSON.stringify({ ...times, readingTheWorld: read, loadingThePageAtMost: load }));
  for (const [what, ms] of Object.entries(times)) expect(ms, what).toBeLessThan(5_000);
});

test("a group shows its entities with those of other groups at its edge, and every way up works", async ({ page }) => {
  test.setTimeout(120_000);
  await open(page);
  await bubble(page, "person").click();

  // 2. Its own entities, and those that link into it, faded at the edge.
  await expect(page).toHaveURL(/\/world\?group=people%2Fperson$/);
  await expect(crumbs(page)).toHaveText("Map › person");
  await expect(inside(page, "person")).toHaveCount(24);
  await expect(edge(page)).toHaveCount(8);
  const fade = (l: Locator) => l.locator(".ml-dot").evaluate((el) => Number(getComputedStyle(el).opacity));
  expect(await fade(edge(page).first())).toBeLessThan(0.6);
  expect(await fade(inside(page, "person").first())).toBe(1);
  const [own, others] = [Object.values(await places(inside(page, "person"))), Object.values(await places(edge(page)))];
  const [from, to] = [Math.min(...own.map(([x]) => x)), Math.max(...own.map(([x]) => x))];
  for (const [x] of others) expect(x < from || x > to, `${x} is between ${from} and ${to}`).toBe(true);
  // A sprite keeps its own colours beside the lines.
  expect(await inside(page, "person").first().locator(".pixel path").first().evaluate((el) => getComputedStyle(el).fill)).not.toBe("none");
  // Both kinds of link are drawn, and the filter takes the confirmed ones away.
  const confirmed = board(page, "person").locator('path[data-tone="model"]');
  expect((await confirmed.getAttribute("d"))!.length).toBeGreaterThan(20);
  // The server says which links a filter keeps. It answers one read of World at a time, so
  // the links go once a read that is already out has ended and this one has too.
  await moreViews(page);
  await map(page).getByRole("button", { name: "Model links" }).click();
  await expect(confirmed).toHaveCount(0, { timeout: 60_000 });
  await map(page).getByRole("button", { name: "Model links" }).click();

  // 2. One at the edge leads to its own group, where it is marked and has the focus.
  const other = edge(page).first();
  const [name, group] = (await other.getAttribute("aria-label"))!.split(", in ");
  await other.click();
  await expect(crumbs(page)).toHaveText("Map › " + group);
  await expect(inside(page, group).and(page.locator("[aria-current]"))).toHaveAccessibleName(name);
  await expect(page.locator(":focus")).toHaveAccessibleName(name);
  await page.goBack();
  await expect(crumbs(page)).toHaveText("Map › person");

  // 3. An entity opens in place, with its details.
  const one = inside(page, "person").first();
  const [chosen, called] = [(await one.getAttribute("data-node"))!, (await one.getAttribute("aria-label"))!];
  await one.click();
  await expect(page).toHaveURL(new RegExp(`/world\\?focus=${chosen}&open=1$`));
  await expect(crumbs(page)).toHaveText("Map › person › " + called);
  await expect(map(page).getByRole("group", { name: "Attached to " + called })).toBeVisible({ timeout: 30_000 });
  await expect(map(page).getByRole("region", { name: "Selected context" }).getByRole("heading", { name: called, exact: true })).toBeVisible();
  // 9. This level in words too.
  await expect(map(page).getByRole("group", { name: "Evidence and connections" })).toHaveAccessibleDescription(new RegExp(`^${called}, person\\. Active\\. \\d+ connections: `));

  // 4. Escape, the background and the breadcrumb go up one level at a time.
  await page.keyboard.press("Escape");
  await expect(inside(page, "person")).toHaveCount(24);
  await expect(page.locator(":focus")).toHaveAttribute("data-node", chosen);
  await page.keyboard.press("Escape");
  await expect(board(page, "Map")).toBeVisible();
  await expect(page).toHaveURL(/\/world$/);
  await expect(page.locator(":focus")).toHaveAttribute("data-group", "people/person");
  // 9. The keyboard alone goes down again.
  await page.keyboard.press("Enter");
  await expect(board(page, "person")).toBeFocused();
  await page.keyboard.press("Tab");
  await expect(inside(page, "person").first()).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(map(page).locator(".km-ring")).toBeVisible({ timeout: 30_000 });
  await map(page).locator(".km-plane").click({ position: { x: 5, y: 5 } });
  await expect(inside(page, "person")).toHaveCount(24);
  await board(page, "person").locator(".km-plane").click({ position: { x: 3, y: 3 } });
  await expect(board(page, "Map")).toBeVisible();

  // 5. Back returns to each, with the level and what was chosen.
  await page.goBack();
  await expect(crumbs(page)).toHaveText("Map › person");
  await page.goBack();
  await expect(map(page).locator(".km-ring")).toBeVisible({ timeout: 30_000 });
  await page.reload();
  await expect(map(page).locator(".km-ring")).toBeVisible({ timeout: 60_000 });
  await crumbs(page).getByRole("link", { name: "person" }).click();
  await expect(inside(page, "person")).toHaveCount(24);
  await crumbs(page).getByRole("link", { name: "Map" }).click();
  await expect(page).toHaveURL(/\/world$/);

  // The guides (#193) take the place of a level, and going back finds the same one.
  await page.goto(new URL("/world?group=yours%2Fboat&quiet=1", page.url()).href);
  await expect(inside(page, "boat")).toHaveCount(20, { timeout: 30_000 });
  const guides = map(page).getByRole("switch", { name: "Guides" });
  await moreViews(page);
  await guides.check();
  await expect(page).toHaveURL(/\/world\?group=yours%2Fboat&quiet=1&guides$/);
  await expect(map(page)).toContainText("No accepted points yet.");
  await expect(board(page, "boat")).toHaveCount(0);
  await expect(crumbs(page)).toHaveCount(0);
  await guides.uncheck();
  await expect(page).toHaveURL(/\/world\?group=yours%2Fboat&quiet=1$/);
  await expect(inside(page, "boat")).toHaveCount(20);

  // A group that is not there says so.
  await page.goto(new URL("/world?group=yours%2Fnothing", page.url()).href);
  await expect(map(page)).toContainText("This group is unavailable.", { timeout: 30_000 });
  await map(page).getByRole("link", { name: "Open map" }).click();
  await expect(board(page, "Map")).toBeVisible();
});

test("search finds a group, an entity and a topic, and opens its level", async ({ page }) => {
  test.setTimeout(120_000);
  await open(page);
  const field = map(page).getByRole("searchbox", { name: "Find a name, a group or a topic" });
  const result = (name: string) => map(page).locator(".km-results").getByRole("button", { name, exact: true });

  await field.fill("boat");
  await expect(result("Show Boat crew")).toBeVisible();
  // Escape closes the results and stays on this level.
  await page.keyboard.press("Escape");
  await expect(map(page).locator(".km-results")).toHaveCount(0);
  await expect(board(page, "Map")).toBeVisible();
  await field.fill("boat");
  await result("Show the group boat").click();
  await expect(crumbs(page)).toHaveText("Map › boat");
  await expect(inside(page, "boat")).toHaveCount(20);
  await expect(board(page, "boat")).toBeFocused();

  await field.fill("Heron One");
  await page.keyboard.press("Enter");
  await expect(crumbs(page)).toHaveText("Map › boat › Heron One");

  // A topic opens the entity with most of its records, with the topic chosen.
  await field.fill("gauge read");
  await result("Show the topic Gauge readings at Maya Reed").click();
  await expect(crumbs(page)).toHaveText("Map › person › Maya Reed");
  const detail = map(page).getByRole("region", { name: "Selected context" });
  await expect(detail.getByRole("heading", { name: "Gauge readings" })).toBeVisible({ timeout: 30_000 });
  await expect(detail).toContainText("2 records");
  await page.reload();
  await expect(detail.getByRole("heading", { name: "Gauge readings" })).toBeVisible({ timeout: 60_000 });
  // Enter is enough when nothing else has the words.
  await field.fill("night rota");
  await expect(result("Show the topic Lantern night rota at Ravi Reed")).toBeVisible();
  await page.keyboard.press("Enter");
  await expect(crumbs(page)).toHaveText("Map › person › Ravi Reed");
  await field.fill("no such thing");
  await expect(map(page).locator(".km-results")).toHaveText("No matches in World");
});

test("the map fits a phone and both themes, and quiet entities come and go without moving another", async ({ page }) => {
  test.setTimeout(180_000);
  await open(page, "/world?group=people%2Fperson");
  await expect(inside(page, "person")).toHaveCount(24, { timeout: 60_000 });

  // Every label is readable: none covers another's, on a wide board or on a phone.
  const levels = ["/world", "/world?group=people%2Fperson", "/world?focus=person-000&open=1"];
  for (const width of [1280, 800, 360, 320]) {
    await page.setViewportSize({ width, height: 900 });
    for (const address of levels.slice(0, 2)) {
      await page.goto(new URL(address, page.url()).href);
      await expect(map(page).locator(".ml-board")).toBeVisible({ timeout: 60_000 });
      expect(await overlaps(page), `${address} at ${width}`).toEqual([]);
      if (address === levels[1]) expect(await strays(page), `at ${width}`).toEqual([]);
      expect(await page.evaluate(() => document.documentElement.scrollWidth), `${address} at ${width}`).toBeLessThanOrEqual(width);
    }
  }
  await page.setViewportSize({ width: 1280, height: 900 });
  await page.goto(new URL(levels[1], page.url()).href);
  await expect(inside(page, "person")).toHaveCount(24, { timeout: 60_000 });

  // 30 are quiet and hidden. Showing them moves no one, and the whole group has them all.
  await expect(board(page, "person")).toContainText("30 quiet and hidden");
  await board(page, "person").getByRole("link", { name: "Show all 130" }).click();
  await expect(inside(page, "person")).toHaveCount(130);
  const before = await places(inside(page, "person"));
  await map(page).getByRole("switch", { name: "Show quiet ones" }).check();
  await expect(inside(page, "person")).toHaveCount(160);
  await expect(board(page, "person").locator("[data-quiet]:not([data-outside])")).toHaveCount(30);
  expect(await places(inside(page, "person"))).toMatchObject(before);
  // Hiding them again from a quiet entity goes back to its group. The switch keeps the focus.
  await page.goto(new URL("/world?focus=person-040", page.url()).href);
  await expect(crumbs(page)).toHaveText("Map › person › Maya Reed 2".replace("Maya Reed 2", ALL.find((e) => e.id === "person-040")!.name), { timeout: 60_000 });
  const quiet = map(page).getByRole("switch", { name: "Show quiet ones" });
  await quiet.focus();
  await page.keyboard.press("Space");
  await expect(crumbs(page)).toHaveText("Map › person");
  await expect(quiet).toBeFocused();

  if (process.env.AGENT_SHOTS) {
    for (const theme of ["dark", "light"] as const) {
      for (const [address, name] of [[levels[0], "map-groups"], [levels[1], "map-group"], [levels[2], "map-entity"]]) {
        await page.goto(new URL(address, page.url()).href);
        await expect(map(page).locator(".ml-board, .km-ring")).toBeVisible({ timeout: 60_000 });
        await shotTheme(page, theme);
        await page.evaluate(() => document.fonts.ready);
        // The colours change over a moment.
        await page.waitForTimeout(400);
        const [all, plane] = [(await map(page).boundingBox())!, (await map(page).locator(".km-board").boundingBox())!];
        await page.screenshot({ path: join(ROOT, `web/shots/live/${name}-${theme}.png`), clip: { ...all, height: plane.y + plane.height + 14 - all.y }, fullPage: true });
      }
    }
  }
});

// The importance of an entity (#167) is its size here too.
test("an entity in a group is as large as its score, and the largest moves and covers nothing", async ({ page }) => {
  test.setTimeout(180_000);
  await open(page, "/world?group=people%2Fperson");
  await expect(inside(page, "person")).toHaveCount(24, { timeout: 60_000 });
  type Node = { id: string; score: number };
  const view = await page.evaluate(() => fetch("/view/world").then((reply) => reply.json()));
  const nodes: Node[] = view.panels.graph.data.nodes;
  const score = Object.fromEntries(nodes.map((n) => [n.id, n.score]));
  const sizes = () => map(page).locator("[data-node]").evaluateAll((all) =>
    all.map((el) => [el.getAttribute("data-node")!, el.querySelector<HTMLElement>(".ml-dot")!.offsetWidth] as const));
  const drawn = (await sizes()).sort(([a], [b]) => score[a] - score[b]);
  expect(drawn.length).toBe(32);
  expect(score[drawn.at(-1)![0]]).toBeGreaterThan(score[drawn[0][0]]);
  for (const [n, [id, size]] of drawn.entries()) {
    if (!n) continue;
    const [before, smaller] = drawn[n - 1];
    if (score[id] === score[before]) expect(size, id).toBe(smaller);
    else expect(size, id).toBeGreaterThanOrEqual(smaller);
  }
  expect(drawn.at(-1)![1]).toBeGreaterThan(drawn[0][1]);

  // Every third gets the highest score there is, then every one, and the rest have none.
  for (const width of [1280, 800, 360]) {
    await page.setViewportSize({ width, height: 900 });
    await page.unroute(/\/view\/world(\?|$)/);
    await page.reload();
    await expect(inside(page, "person")).toHaveCount(24, { timeout: 60_000 });
    const before = await places(map(page).locator("[data-node]"));
    for (const each of [3, 1]) {
      nodes.forEach((n, i) => (n.score = i % each ? 0 : 100));
      await page.unroute(/\/view\/world(\?|$)/);
      await page.route(/\/view\/world(\?|$)/, (route) => route.fulfill({ json: view }));
      await page.reload();
      await expect(inside(page, "person")).toHaveCount(24, { timeout: 60_000 });
      const scale = width === 360 ? 0.8 : 1;
      expect(new Set((await sizes()).map(([, size]) => size))).toEqual(new Set((each === 1 ? [72] : [36, 72]).map((size) => Math.round(size * scale))));
      expect(await places(map(page).locator("[data-node]")), `at ${width}`).toEqual(before);
      expect(await overlaps(page), `at ${width}`).toEqual([]);
      expect(await strays(page), `at ${width}`).toEqual([]);
      // The ring around the mark is on the board too.
      const cut = await map(page).locator(".km-plane").evaluate((plane) => {
        const board = plane.getBoundingClientRect();
        return [...plane.querySelectorAll(".ml-dot, .ml-label")].filter((el) => {
          const [box, ring] = [el.getBoundingClientRect(), el.className === "ml-dot" ? 5 : 0];
          return box.left - ring < board.left || box.right + ring > board.right || box.top - ring < board.top || box.bottom + ring > board.bottom;
        }).map((el) => el.textContent);
      });
      expect(cut, `at ${width}`).toEqual([]);
    }
  }
});

test("adding one entity moves no group and no other entity", async ({ page }) => {
  test.setTimeout(120_000);
  await open(page);
  const groups = map(page).locator("[data-group]");
  await expect(groups).toHaveCount(GROUPS.length, { timeout: 60_000 });
  const before = { map: await places(groups), boat: {}, first: {} };
  await page.goto(new URL("/world?group=yours%2Fboat", page.url()).href);
  await expect(inside(page, "boat")).toHaveCount(20, { timeout: 60_000 });
  before.boat = await places(inside(page, "boat"));
  await page.goto(new URL("/world?group=yours%2Fproject", page.url()).href);
  await expect(inside(page, "project")).toHaveCount(24, { timeout: 60_000 });
  before.first = await places(inside(page, "project"));

  // Their names and ids sort before all the others. The boat has more links than some that
  // were there, so it ranks above them too.
  const on = (...ids: string[]) => "links:\n" + ids.map((to) => `  - {to: ${to}, label: Depends on, direction: up, strength: strong, since: 2026-11-01T00:00:00Z}\n`).join("");
  put("aa-boat", "name: Avocet\nentity: {id: aa-boat, kind: yours/boat}\n" + on(...[0, 1, 2, 3].map((n) => id("site", n))));
  put("aa-project", "name: Alder walk\nentity: {id: aa-project, kind: yours/project}\n" + on("aa-boat"));
  put("kind-barn", "kind: barn\nabout: An invented barn, such as Ash barn\n");
  put("aa-barn", "name: Ash barn\nentity: {id: aa-barn, kind: yours/barn}\n" + on("aa-boat"));

  await page.goto(new URL("/world", page.url()).href);
  await expect(groups).toHaveCount(GROUPS.length + 1, { timeout: 60_000 });
  expect(await places(groups)).toMatchObject(before.map);
  await page.goto(new URL("/world?group=yours%2Fboat", page.url()).href);
  await expect(inside(page, "boat")).toHaveCount(21, { timeout: 60_000 });
  expect(await places(inside(page, "boat"))).toMatchObject(before.boat);
  await page.goto(new URL("/world?group=yours%2Fproject", page.url()).href);
  await expect(board(page, "project")).toContainText("24 of 191 inside", { timeout: 60_000 });
  expect(await places(inside(page, "project"))).toEqual(before.first);
});

// Issue 328: a link ran behind the items between its ends, so they looked linked too.
test("a link goes around the items it does not join, and showing the quiet ones moves none", async ({ page }) => {
  test.setTimeout(120_000);
  // From the left on a wide board: three, one, two, four. A row on a phone has the first three.
  const dock = (n: number, name: string, to?: number) => put("dock-" + n, `name: ${name}\nentity: {id: dock-${n}, kind: yours/dock}\n` +
    (to ? `links:\n  - {to: dock-${to}, label: Depends on, direction: up, strength: strong, since: 2026-11-01T00:00:00Z}\n` : ""));
  put("kind-dock", "kind: dock\nabout: An invented dock, such as Cedar dock\n");
  dock(1, "Cedar dock");
  dock(2, "Willow dock", 3);
  dock(3, "Harbor dock", 4);
  dock(4, "Lantern dock");
  await open(page, "/world?group=yours%2Fdock");
  await expect(inside(page, "dock")).toHaveCount(4, { timeout: 60_000 });
  const rows = async () => new Set(Object.values(await places(inside(page, "dock"))).map(([, y]) => y)).size;
  await expect.poll(rows).toBe(1);
  for (const width of [1280, 800, 360]) {
    await page.setViewportSize({ width, height: 900 });
    // The board takes its new shape a moment after the window does.
    await expect.poll(() => strays(page), `at ${width}`).toEqual([]);
  }
  await page.setViewportSize({ width: 1280, height: 900 });
  await expect.poll(rows).toBe(1);
  const before = await places(inside(page, "dock"));
  await map(page).getByRole("switch", { name: "Show quiet ones" }).check();
  expect(await places(inside(page, "dock"))).toEqual(before);
  await moreViews(page);
  await map(page).getByRole("button", { name: "Model links" }).click();
  await expect(board(page, "dock").locator("svg path")).toHaveCount(0, { timeout: 60_000 });
  expect(await places(inside(page, "dock"))).toEqual(before);
});
