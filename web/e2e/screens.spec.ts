// Done-when 1, 2 and 6, and sentences 2, 5, 6, 7 and 8 of issue 15.
import { PAGES, expect, open, test } from "./support";

const panel = (page: import("@playwright/test").Page, screen: string, id: string) => page.locator(`[data-panel="${screen}.${id}"]`);
const screenOf = (name: string) => name.replace("-money", "");

test.describe("every screen opens from the built files alone, with the network off", () => {
  for (const p of PAGES) {
    test(`${p.name}: ${p.path}`, async ({ page }) => {
      await open(page, p.path);
      await expect(page.getByRole("heading", { level: 1 })).toHaveText(p.heading);
      await expect(page.getByRole("navigation", { name: "Screens" }).getByRole("link")).toHaveCount(8);
      const ids = await page.locator("[data-panel]").evaluateAll((els) => els.map((e) => (e as HTMLElement).dataset.panel));
      expect(ids).toEqual(p.panels.map((id) => `${screenOf(p.name)}.${id}`));
      for (const id of p.panels) await expect(panel(page, screenOf(p.name), id)).toHaveAttribute("data-state", "filled");
    });
  }
});

test.describe("every panel renders filled, empty, loading and failed from fixtures", () => {
  const WORDS = { empty: null, loading: /Loading/, failed: /Could not load/ } as const;
  for (const p of PAGES) {
    for (const state of ["empty", "loading", "failed"] as const) {
      test(`${p.name}: ${state}`, async ({ page }) => {
        await open(page, p.path, state);
        for (const id of p.panels) {
          const el = panel(page, screenOf(p.name), id);
          await expect(el, `${p.name}.${id}`).toHaveAttribute("data-state", state);
          const words = WORDS[state];
          if (words) await expect(el).toContainText(words);
          else await expect(el.locator("[data-empty]")).not.toBeEmpty();
          if (state === "loading") await expect(el).toHaveAttribute("aria-busy", "true");
        }
      });
    }
  }

  test("a screen whose view model cannot be read fails every panel, in words", async ({ page, guard }) => {
    await open(page, "/ledger", "no-such-fixture");
    for (const id of PAGES.find((x) => x.name === "ledger")!.panels) {
      await expect(panel(page, "ledger", id)).toHaveAttribute("data-state", "failed");
      await expect(panel(page, "ledger", id)).toContainText("404");
    }
    // The one error expected here is the browser's own note of the 404.
    expect(guard.errors).toEqual([expect.stringContaining("404 (Not Found)")]);
    guard.errors.length = 0;
  });

  test("partial data says so in words: a paused job", async ({ page }) => {
    await open(page, "/s/atlas-slip", "paused");
    const out = panel(page, "compare", "outcomes");
    await expect(out).toContainText("Partial: 312 of 600 runs. Every share below is partial.");
    await expect(out).toContainText("Paused: needs budget");
  });

  test("partial data says so in words: a running job", async ({ page }) => {
    await open(page, "/s/atlas-slip", "running");
    const out = panel(page, "compare", "outcomes");
    await expect(out).toContainText("Partial: 84 of 120 runs so far.");
    await expect(out.getByRole("progressbar")).toHaveAttribute("aria-valuenow", "70");
  });

  test("stale data says so in words", async ({ page }) => {
    await open(page, "/ledger");
    await expect(panel(page, "ledger", "forecasts")).toContainText("Stale: Calendar has not synced for 2 days");
    await open(page, "/sources");
    const row = panel(page, "sources", "sources").getByRole("row", { name: /WhatsApp/ });
    await expect(row).toContainText("Stale");
    await expect(row).toContainText("nothing new in 6 days");
  });
});

// UI audit: an empty panel said it was empty twice, and World gave the same instruction
// above and below the map.
test("a screen says each thing once", async ({ page }) => {
  await open(page, "/ledger", "empty");
  const chart = panel(page, "ledger", "reliability");
  await expect(chart.locator("[data-empty]")).toHaveText("Nothing to plot until forecasts are scored.");
  await expect(chart.locator("h2 span")).toHaveCount(0);
  await open(page, "/world");
  const map = page.getByRole("region", { name: "Knowledge map" });
  await expect(map).toContainText("Choose a person, project or thing");
  await expect(map).not.toContainText("Choose a group");
});

// #265. The example world holds ten things. It drew six circles marked with a count, and
// no name of a thing, until you chose a group.
test("World with twelve things or fewer draws each by name, with no group step", async ({ page }) => {
  await open(page, "/world");
  const graph = panel(page, "world", "graph");
  const map = graph.getByRole("region", { name: "Map", exact: true });
  await expect(map.getByRole("group", { name: "Map" }).locator("[data-node]")).toHaveCount(10);
  await expect(map.locator("[data-group]")).toHaveCount(0);
  for (const name of ["Maya Okafor", "Northwind", "Lease, Elm St", "Storage"])
    await expect(map.getByRole("link", { name, exact: true })).toBeVisible();
  await expect(map.locator("svg path[data-known]")).not.toHaveCount(0);
  // Everything is drawn: there is no level to go back to, and nothing left out to explain.
  await expect(graph.getByRole("navigation", { name: "Breadcrumb" })).toHaveCount(0);
  await expect(graph.locator(".km-guide")).toHaveCount(0);
});

test.describe("every row of “Where each feature lives” has its panel", () => {
  const FEATURES: Array<[string, string, string, string, RegExp[]]> = [
    ["Situations, choices, a pick or the reason there is none", "/today", "today", "situations", [/Atlas migration will miss/, /Ahead · no pick over B/, /Renew/]],
    ["The later, held-back and missed lists", "/today", "today", "more", [/Later\s*2/, /Held back\s*2/, /Missed\s*1/]],
    ["Action items, and the “maybe” list", "/today", "today", "actions", [/You owe/, /Owed to you/, /Maybe\s*3/]],
    ["Check-ins, the weekly review, the check-in question", "/today", "today", "checkins", [/How did the on-call swap talk with Daniel go\?/, /weekly review/]],
    ["Model health; trigger notes (ranked down, off)", "/today", "today", "health", [/Brier score/, /ranked down/, /Calendar conflict · off/]],
    ["Job progress; failed and partial shares", "/s/atlas-slip", "compare", "outcomes", [/Done/, /9 runs failed/, /Run failed/]],
    ["What would change the ranking", "/s/atlas-slip", "compare", "ranking", [/What would change the ranking/, /Model believes 40%/]],
    ["Why a choice failed in the runs where it did", "/s/atlas-slip", "compare", "split", [/Why the runs split/, /Daniel declines in 48% of runs/]],
    ["The if-then plan offered at the end", "/chat/maya", "rehearse", "chat", [/If you take A · your plan/, /If Maya has not replied by Thursday 10:00/]],
    ["Kinds and badges", "/world", "world", "kinds", [/vendor/, /assumed/, /Scored, 3 of 5/]],
    ["Packs and their tiers", "/world", "world", "packs", [/Tier 3 · Scored here/, /data only/]],
    ["Methods", "/world", "world", "methods", [/Negotiation book/, /recalled, not checked/]],
    ["Intake and drafts", "/world", "world", "intake", [/question 3 of 3/, /termination terms/, /Confirm/]],
    ["Merge proposals; things nothing could classify", "/world", "world", "found", [/The same thing twice\?/, /Fits no kind/, /INV-20391/]],
    ["Playbook lessons with helped and harmed counts", "/world", "world", "methods", [/Playbook/, /Helped 7 · harmed 1/]],
    ["Beliefs, the untested count, card versions", "/world/person/maya", "entity", "beliefs", [/card v14/, /3 untested/]],
    ["Stated goals", "/world/person/maya", "entity", "goals", [/Hold the customer-facing date for Atlas/, /The 19th is the one date I can't move\./]],
    ["Forecasts and corrections", "/ledger", "ledger", "forecasts", [/correction/, /kept, no longer scored/]],
    ["Said versus happened", "/ledger", "ledger", "reliability", [/Said versus happened/, /148 forecasts, 5 bins/]],
    ["The judge's spot checks", "/ledger", "ledger", "judge", [/Review a reply/, /Agree/, /Can't tell/]],
    ["Scope, stale sources and sign-in errors", "/sources", "sources", "sources", [/4 DMs, #atlas/, /Stale/, /Needs sign-in/]],
    ["The never-read list", "/sources", "sources", "never", [/#hr-private/]],
    ["Automated senders, why, and your word on one", "/sources", "sources", "automated", [/631 records from 4 senders/, /notifications@code\.example/, /List-Id/, /you said it is a person/]],
    ["Inbox receipts", "/sources", "sources", "inbox", [/notes-misc\.txt/, /Fits no route/]],
    ["Erase, export, snapshot", "/sources", "sources", "home", [/Export everything/, /Delete everything/, /Snapshots/]],
  ];
  for (const [feature, path, screen, id, probes] of FEATURES) {
    test(feature, async ({ page }) => {
      await open(page, path);
      const el = panel(page, screen, id);
      await el.locator("details:not([open]) > summary").evaluateAll((ss) => ss.forEach((s) => (s.parentElement as HTMLDetailsElement).open = true));
      for (const probe of probes) await expect(el).toContainText(probe);
    });
  }
});

test.describe("the design choice worth keeping, screen by screen", () => {
  test("Today: every situation says why it surfaced; model health sits beside the advice", async ({ page }) => {
    await open(page, "/today");
    const cards = panel(page, "today", "situations").locator("article");
    await expect(cards).toHaveCount(3);
    for (const card of await cards.all()) await expect(card.locator("[data-why]")).toHaveText(/^Surfaced (because|from|by) \S+/);
    await expect(cards.first().locator("q")).toHaveText("need a real date before Thursday");
    const ahead = cards.first().locator("[data-ahead]");
    await expect(ahead).toHaveCount(1);
    await expect(ahead).toContainText("A · Tell Maya today, with a cut-scope plan Ahead · no pick over B");
    await expect(page.locator("aside").locator('[data-panel="today.health"]')).toBeVisible();
  });

  test("Compare: intervals, not single numbers; your own record; the weakest persona", async ({ page }) => {
    await open(page, "/s/atlas-slip");
    const bars = panel(page, "compare", "outcomes").getByRole("img", { name: /80% interval: \d+ to \d+%/ });
    await expect(bars).toHaveCount(12);
    await expect(panel(page, "compare", "split")).toContainText("Your own record agrees in direction.");
    await expect(panel(page, "compare", "trust")).toContainText("the weakest");
  });

  test("Runs: each simulated message cites its grounding; engine state is in another voice", async ({ page }) => {
    await open(page, "/s/atlas-slip/runs/0417");
    const events = panel(page, "runs", "run").locator("li[data-kind='simulated']");
    await expect(events).toHaveCount(5);
    for (const ev of await events.all()) await expect(ev.locator("[data-grounded]")).toHaveText(/^Grounded in /);
    const voice = await panel(page, "runs", "run").evaluate((el) => {
      const said = el.querySelector("li p")!, state = el.querySelector("[data-state-line]")!;
      return [getComputedStyle(said).fontFamily, getComputedStyle(state).fontFamily];
    });
    expect(voice[1]).toMatch(/Plex Mono/);
    expect(voice[0]).not.toMatch(/Mono/);
  });

  test("Rehearse: one sample of twenty with the spread beside it; no send button", async ({ page }) => {
    await open(page, "/chat/maya");
    await expect(panel(page, "rehearse", "chat")).toContainText("sample 1 of 20 shown");
    await expect(panel(page, "rehearse", "replies").getByRole("img", { name: /of 20 samples/ })).toHaveCount(5);
    const names = await page.getByRole("button").or(page.getByRole("link")).allInnerTexts();
    const sending = names.map((n) => n.trim()).filter((n) => /\bsend\b/i.test(n));
    expect(sending.every((n) => ["Send to the simulation", "Send as email"].includes(n)), sending.join(", ")).toBe(true);
  });

  test("World: assumed entities are drawn dashed and named so; intake shows a draft before saving", async ({ page }) => {
    await open(page, "/world");
    const node = panel(page, "world", "graph").locator("[data-node='northwind']");
    await expect(node).toHaveAttribute("data-scored", "false");
    await expect(node.locator(".ml-dot")).toHaveCSS("border-style", "dashed");
    await expect(node).toHaveAccessibleDescription("Assumed, not scored yet");
    await expect(panel(page, "world", "graph").getByRole("group", { name: "Legend" })).toContainText("Assumed, not scored yet");
    await expect(panel(page, "world", "intake")).toContainText("nothing is saved until you confirm");
    await expect(panel(page, "world", "intake").getByRole("button", { name: "Confirm" })).toBeVisible();
  });

  test("Entity card: beliefs carry confidence, evidence, expiry and a candidate state; measured apart", async ({ page }) => {
    await open(page, "/world/person/maya");
    const beliefs = panel(page, "entity", "beliefs");
    await expect(beliefs.getByRole("columnheader")).toHaveText(["When", "Then she", "Confidence", "Evidence", "Last seen", "State"]);
    await expect(beliefs).toContainText("Expires 31 Dec");
    await expect(beliefs).toContainText("Candidate, needs 3");
    await expect(panel(page, "entity", "communicates")).toContainText("measured");
    await expect(page.locator("main")).not.toContainText(/\btrait score:|\bpersonality type\b/i);
  });

  test("Ledger: a forecast for a choice not taken is closed as void, not scored", async ({ page }) => {
    await open(page, "/ledger");
    const row = panel(page, "ledger", "forecasts").getByRole("row", { name: /Maya hears it from Daniel first/ });
    await expect(row).toContainText("not scored: you took A");
    await expect(row.locator("td[data-score]")).toHaveText("");
  });

  test("Sources: scope per person and channel; export is one click; delete asks twice and shows what will go", async ({ page }) => {
    await open(page, "/sources");
    await expect(panel(page, "sources", "sources").getByRole("columnheader", { name: "Scope" })).toBeVisible();
    const home = panel(page, "sources", "home");
    await expect(home.getByRole("button", { name: "Export everything" })).toBeVisible();
    await home.getByRole("button", { name: "Delete everything" }).click();
    const ask = home.getByRole("alertdialog");
    await expect(ask).toContainText("This deletes");
    await expect(ask).toContainText("412 MB");
    await expect(ask.getByRole("button", { name: "Keep everything" })).toBeFocused();
    await ask.getByRole("button", { name: "Delete everything for good" }).click();
    await expect(home).toContainText("Nothing was deleted");
    await expect(panel(page, "sources", "inbox")).toContainText("Unclassified");
  });
});

test.describe("each screen links to the settings.toml lines that govern it", () => {
  for (const p of PAGES) {
    test(p.name, async ({ page }) => {
      await open(page, p.path);
      const links = page.locator("[data-settings] a");
      const n = await links.count();
      expect(n).toBeGreaterThan(0);
      const targets = await links.evaluateAll((as) => as.map((a) => ({ href: (a as HTMLAnchorElement).href, key: (a as HTMLElement).dataset.key! })));
      for (const { href, key } of targets) {
        const line = Number(new URL(href).hash.replace(/^#L/, ""));
        await page.goto(href);
        const text = await page.locator("body").innerText();
        const lines = text.split("\n");
        const [section, leaf] = [key.split(".").slice(0, -1).join("."), key.split(".").at(-1)];
        expect(lines[line - 1], `${href} for ${key}`).toMatch(new RegExp(`^${leaf}\\s*=`));
        const header = lines.slice(0, line).reverse().find((l) => /^\[.*\]$/.test(l));
        expect(header, `${key} sits under [${section}]`).toBe(`[${section}]`);
      }
      expect(page.url()).toMatch(/^http:\/\/127\.0\.0\.1:\d+\//);
    });
  }
});
