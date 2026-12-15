// #23 · an invented supplier, an estimate and the link between them, on a fresh store.
import { test, expect } from "@playwright/test";
import { execFileSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

test("a new quoted order reaches a four-choice delivery simulation", async ({ page }) => {
  test.setTimeout(150_000);
  const data = mkdtempSync(join(tmpdir(), "rehearsal-quote-"));
  const binary = join(import.meta.dirname, "../../target/debug/rehearsal");
  const cli = (args: string[], input?: string) =>
    execFileSync(binary, ["--data", data, ...args], {
      encoding: "utf8", input, env: { ...process.env, REHEARSAL_EXAMPLE_ROOT: data, REHEARSAL_EXAMPLE_SEED: "42" },
    });
  try {
    for (const [name, kind] of [["Kestrel", "supplier"], ["Box shipment", "order"]]) {
      cli(["intake"], [kind === "order" ? "Boxes for the survey." : name + " for the box shipment.", "thing", name, "delivery/" + kind,
        "Order placed", "Supplier lead time", "Arrival within 14 days", "Quotes", "yes", ""].join("\n"));
    }
    // Use the order's readable name in the interview and its stable key in the quote.
    const quotes = join(data, "box-quotes.csv");
    writeFileSync(quotes, readFileSync(join(import.meta.dirname, "../../packs/delivery/fixtures/exports/quotes.csv"), "utf8").replace("po-201,", "box-shipment,"));
    cli(["add", quotes,
      "--as", "delivery/quotes_csv", "--source", "quotes"]);
    const { described } = JSON.parse(cli(["recommend", "Order the boxes today?", "--about", "box-shipment", "--wait", "0", "--json"]));
    await page.goto(cli(["up"]).match(/Open the screens: (\S+)/)![1]);
    await page.goto(new URL("/s/" + described, page.url()).href);
    await expect(page.locator(".cmp")).toContainText(/within 14 days/i, { timeout: 120_000 });
    const take = page.locator('[data-panel="compare.take"]');
    const choices = take.getByRole("radio");
    await expect(choices).toHaveCount(4);
    await expect(take.getByRole("button",{name:"I’m taking this"})).toBeEnabled({timeout:120_000});
    await expect(page.locator(".cmp")).toContainText("80% interval");
    const leadTime = page.locator(".cmp tr").filter({hasText:"Median across answered runs"});
    await expect.soft(leadTime).toContainText("How long until the goods are received?", {timeout:1500});
    await expect.soft(leadTime).toContainText("4 days 14 hours", {timeout:1500});
    await expect.soft(leadTime).toContainText("3 days 14 hours to 10 days 12 hours", {timeout:1500});
    await expect.soft(leadTime).not.toContainText(/\d+\.\d+ days/, {timeout:900});
    await expect(page.locator('[data-panel="compare.trust"]')).not.toContainText(/replies|personal|voice/i);
    await expect(page.locator('[data-panel="compare.trust"]')).toContainText("Box shipment");
    for (const choice of await choices.all()) {
      await choice.check();
      await expect(take.getByRole("button", { name: "I’m taking this" })).toHaveCount(1);
      await expect(take.getByRole("form")).toHaveAccessibleName((await choice.locator("..").innerText()).trim());
      await expect(take.getByRole("link", { name: "Rehearse" })).toHaveCount(0);
    }
    await expect(take).toContainText(/ask the supplier/i);
    await expect(take).toContainText(/in a week/i);
    await take.getByRole("radio",{name:/ask the supplier/i}).check();
    await take.getByRole("link",{name:"Open the runs"}).click();
    await expect(page.locator("main")).toContainText(/where the runs went/i);
    await expect(page.locator("[data-state-line]").first()).toContainText("Box shipment", {timeout:2500});
    await expect(take.getByRole("link", { name: "Rehearse" })).toHaveCount(0);
  } finally {
    cli(["down"]);
    rmSync(data, { recursive: true, force: true, maxRetries: 5 });
  }
});

test("model a supplier, review a link and open the estimate from the phone graph", async ({ page }) => {
  const data = mkdtempSync(join(tmpdir(), "rehearsal-world-"));
  const binary = join(import.meta.dirname, "../../target/debug/rehearsal");
  const cli = (command: string) => execFileSync(binary, ["--data", data, command], { encoding: "utf8" });
  const graph = page.locator('[data-panel="world.graph"]');
  const intake = page.locator('[data-panel="world.intake"]');
  const button = (name: string) => page.getByRole("button", { name, exact: true });
  async function describe(mode: string, name: string, description: string) {
    await button("Add something").click();
    await intake.getByLabel("What are you adding").selectOption(mode);
    await intake.getByLabel("Describe it").fill(description);
    await intake.getByLabel("Name", { exact: true }).fill(name);
  }
  try {
    await page.setViewportSize({ width: 390, height: 844 });
    await page.goto(cli("up").match(/Open the screens: (\S+)/)![1]);
    await page.getByRole("link", { name: "World", exact: true }).click();

    await describe("thing", "Cedar Mill", "Supplies wooden boxes.");
    const kind = intake.getByLabel("What kind is it?");
    await expect(kind).toHaveAccessibleDescription(/work\/project/);
    await expect(intake.locator('datalist option[value="work/project"]')).toHaveCount(1);
    await kind.fill("vendor");
    await intake.getByLabel(/can happen/).fill("Dispatches an order");
    await intake.getByLabel(/depend on/).fill("Number in stock");
    await intake.getByLabel(/want to predict/).fill("When an order ships");
    await intake.getByLabel(/evidence/).fill("Purchase orders");
    await button("Save draft").click();
    await button("Confirm").click();
    const quiet = graph.getByRole("switch", { name: "Show quiet entities" });
    await expect(graph).toContainText("1 quiet entity hidden");
    await expect(graph).not.toContainText("Cedar Mill");
    await quiet.check();
    await expect(graph).toContainText("Cedar Mill");
    await expect(graph).toBeInViewport();

    await describe("number", "Packing time", "Time to pack a crate.");
    await kind.fill("delay");
    await intake.getByLabel(/number do you/).fill("Minutes per crate");
    await intake.getByLabel(/lowest/).fill("10");
    await intake.getByLabel(/highest/).fill("30");
    await intake.getByLabel(/best guess/).fill("20");
    await intake.getByLabel(/how sure/i).fill("80");
    await button("Save draft").click();
    await expect(intake).toContainText("10%");
    await expect(graph).not.toContainText("Packing time");
    await button("Confirm").click();
    await expect(graph).toContainText("Packing time");

    // Mill Road sorts between the two names. The graph should still group the linked pair.
    await describe("thing", "Mill Road", "A second supplier.");
    await kind.fill("vendor");
    await intake.getByLabel(/can happen/).fill("Confirms a quote");
    await intake.getByLabel(/depend on/).fill("Availability");
    await intake.getByLabel(/want to predict/).fill("Delivery time");
    await intake.getByLabel(/evidence/).fill("Quotes");
    await button("Save draft").click();
    await button("Confirm").click();
    await expect(graph).toContainText("Mill Road");

    await describe("link", "Adds delay", "The supplier can increase packing time.");
    await intake.getByLabel("From").selectOption({ label: "Cedar Mill" });
    await expect(intake.locator('select[name="to"] option[value="cedar-mill"]')).toHaveJSProperty("disabled", true);
    await intake.getByRole("combobox", { name: "To", exact: true }).selectOption({ label: "Packing time" });
    await intake.getByLabel(/which way/i).selectOption("up");
    await intake.getByLabel(/how strongly/i).selectOption("strong");
    await button("Save draft").click();
    await expect(intake).toContainText("Cedar Mill → Packing time");
    await button("Confirm").click();
    await expect(graph).toContainText("Adds delay");
    await quiet.uncheck();
    await page.reload();
    await expect(graph).toContainText("3 quiet entities hidden");
    await expect(graph.locator("svg")).toHaveCount(0);
    await quiet.check();
    await expect(graph.locator(".relation-list")).toContainText("up strong");
    const target = graph.locator("svg").getByRole("link", { name: "Packing time" });
    await expect(target).toBeInViewport({ ratio: 1 });
    await expect(graph.locator(".relation-list").getByRole("link")).toHaveCount(2);
    await target.press("Enter");
    await expect(page.getByRole("heading", { level: 1 })).toHaveText("Packing time");
    await expect(page.locator("main")).toContainText("Minutes per crate · 8 to 32, best 20");
    await expect(page.locator("main .gb-assumed:visible").first()).toHaveText("assumed");
    await expect(page.locator("main")).not.toContainText(/Fidelity|Between you|in their own words|enough messages/i);
  } finally {
    cli("down");
    rmSync(data, { recursive: true, force: true });
  }
});

// #189. The two questions open inside the existing answer panel, even on a phone.
test("World shows both directions of open asks and the records behind a possible connection", async ({ page }) => {
  test.setTimeout(150_000);
  const data = mkdtempSync(join(tmpdir(), "rehearsal-both-ways-"));
  const binary = join(import.meta.dirname, "../../target/debug/rehearsal");
  const cli = (args: string[], input?: string) => execFileSync(binary, ["--data", data, ...args], { encoding: "utf8", input });
  const address = (name: string) => name.toLowerCase() + "@example.org";
  const at = new Date(Date.now() - 60_000).toISOString().slice(0, 19) + "Z";
  const message = (from: string, thread: string, body_text: string, cc: string[] = []) => ({
    type: "message", native_id: thread, thread_id: thread, source_ts: at, sender_id: address(from), body_text,
    recipients: { to: [address("Sam")], cc: cc.map(address) }, is_from_self: false,
  });
  try {
    cli(["scope", "add", "survey"]);
    cli(["scope", "allow", "survey", "all"]);
    cli(["ingest", "--stdin"], JSON.stringify({
      source: "survey", account_id: address("Sam"), records: [
        message("Maya", "dates", "Can you check the dates?"),
        message("Maya", "cost", "Could you check the cost?"),
        message("Ann", "depth", "The depth readings are ready.", ["Tomas"]),
        message("Cal", "weather", "The river is clear.", ["Tomas"]),
      ],
    }));
    for (const [name, when, then] of [
      ["Maya", "When I sent the draft", "Checked the dates"],
      ["Ann", "After measuring the river", "Sent the depth readings"],
      ["Cal", "When the weather changed", "Reported visibility"],
      ["Tomas", "When the boats returned", "Put the oars away"],
    ]) {
      cli(["intake"], [name + " works on the survey.", "person", name, "We discussed the survey.",
        when, then, address(name), "survey", "yes", ""].join("\n"));
    }
    cli(["recommend", "Should I check the dates today?", "--about", "maya", "--wait", "0"]);
    await page.setViewportSize({ width: 375, height: 812 });
    await page.goto(cli(["up"]).match(/Open the screens: (\S+)/)![1]);
    await page.goto(new URL("/world", page.url()).href);
    const map = page.getByRole("region", { name: "Knowledge map" });
    const answer = map.getByRole("group", { name: "Answer" });
    await map.getByRole("link", { name: "Both ways" }).click({ timeout: 10_000 });
    const table = answer.getByRole("table");
    await expect(table.getByRole("columnheader")).toHaveText(["Name", "You owe", "They owe", "Last exchange"]);
    await expect(table.getByRole("row", { name: /Maya/ }).getByRole("cell")).toHaveText(["2", "0", new Date(at).getDate() + " " + new Date(at).toLocaleDateString("en", { month: "short" })]);
    await expect(answer).not.toContainText("One way");
    await map.getByRole("link", { name: "Passes through" }).click();
    await expect(answer).toContainText(/lead/i);
    await expect(answer).toContainText("1 pair");
    for (const name of ["Tomas", "Ann", "Cal"]) {
      await expect(answer.getByRole("link", { name })).toBeVisible();
    }
    await answer.getByText("Show records").click();
    await expect(answer.getByRole("listitem")).toHaveCount(2);
    await expect(answer.getByRole("listitem").first()).toContainText("survey");
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(375);
  } finally {
    cli(["down"]);
    rmSync(data, { recursive: true, force: true });
  }
});

// #173, sentence 12: an answer's address shows the same answer on the map.
test("an answer from the terminal opens on the map with its selection, filters and count", async ({ page }) => {
  const data = mkdtempSync(join(tmpdir(), "rehearsal-ask-"));
  const binary = join(import.meta.dirname, "../../target/debug/rehearsal");
  const cli = (...args: string[]) => execFileSync(binary, ["--data", data, ...args], { encoding: "utf8" });
  const ask = (...args: string[]) => JSON.parse(cli("map", ...args, "--json"));
  const thing = (name: string, kind: string) => ({ mode: "thing", kind, name, sentence: name + " in the invented survey.",
    event: "Reports", dependencies: "Weather", prediction: "Will it report?", source: "Site log" });
  const link = (from: string, to: string) => ({ from, to, label: "Relays to", direction: "up", strength: "strong", sentence: "It passes the signal on." });
  try {
    const file = join(data, "world.json");
    writeFileSync(file, JSON.stringify({
      entities: [thing("North Relay", "relay"), thing("South Relay", "relay"), thing("Field Desk", "desk")],
      links: [link("north-relay", "south-relay"), link("south-relay", "field-desk")],
    }));
    cli("intake", "import", file, "--apply");
    const up = cli("up").match(/Open the screens: (\S+)/)![1];
    cli("set", "endpoints.default", "hosted");
    await page.goto(up);
    const answer = page.getByRole("group", { name: "Answer" });

    // The whole grid is quiet. It still has search, and a result opens in place.
    const quiet = ask("quiet");
    await page.goto(new URL("/world", page.url()).href);
    const map = page.getByRole("region", { name: "Knowledge map" });
    await expect(map).toContainText(quiet.matched + " quiet entities hidden");
    await map.getByRole("searchbox").fill("Field Desk");
    await expect(map.getByRole("button", { name: "Show Field Desk" })).toContainText("Quiet");
    await map.getByRole("searchbox").press("Enter");
    await expect(map.locator(".km-state")).toContainText("Quiet");
    await map.getByRole("switch", { name: "Show quiet entities" }).uncheck();
    await expect(map).not.toContainText("Field Desk");
    await page.goto(quiet.address);
    await expect(answer).toContainText("3 matched");
    await expect(answer).toContainText("Quiet");

    const top = ask("top", "--kind", "relay");
    expect(top.matched).toBe(2);
    await page.goto(top.address);
    await expect(answer).toContainText("kind relay");
    await expect(answer).toContainText(`${top.matched} matched`);
    await expect(answer.getByRole("link")).toHaveText(["Show every link", ...top.entities.map((n: { name: string }) => n.name)]);
    await expect(answer).toContainText(top.entities[0].why);
    await expect(answer).not.toContainText("Field Desk");
    // With no entity asked about, the map is on the first one listed.
    await expect(page.getByRole("heading", { name: top.entities[0].name })).toBeVisible();

    const path = ask("path", "North Relay", "Field Desk");
    expect(path.paths[0]).toHaveLength(2);
    await page.goto(path.address);
    await expect(answer).toContainText("North Relay → South Relay");
    await expect(answer).toContainText("South Relay → Field Desk");
    // The map is on the entity asked about.
    await expect(page.getByRole("heading", { name: "North Relay" })).toBeVisible();

    await page.goto(ask("find", "relay", "--limit", "1").address);
    await expect(answer).toContainText("2 matched, 1 shown");
    await expect(page.getByLabel("Find an entity")).toHaveValue("relay");
    await answer.getByRole("link", { name: "Show every link" }).click();
    await expect(answer).toHaveCount(0);
    await expect(page.locator('[data-panel="world.graph"] .relation-list')).toContainText("Relays to");
  } finally {
    cli("down");
    rmSync(data, { recursive: true, force: true });
  }
});

// #183. A draft stays out of the map until review. A recurring thread is a separate decision.
test("review a project identifier, tie a recurring thread and remove it on the card", async ({ page }) => {
  test.setTimeout(150_000);
  const data = mkdtempSync(join(tmpdir(), "rehearsal-identifiers-"));
  const cli = (args: string[], input?: string) =>
    execFileSync(join(import.meta.dirname, "../../target/debug/rehearsal"), ["--data", data, ...args], { encoding: "utf8", input });
  const intake = page.locator('[data-panel="world.intake"]');
  const found = page.locator('[data-panel="world.found"]');
  try {
    const up = cli(["up"]).match(/Open the screens: (\S+)/)![1];
    cli(["scope", "add", "demo-mail"]);
    cli(["scope", "allow", "demo-mail", "person", "maya@example.org"]);
    cli(["ingest", "--stdin"], readFileSync(join(import.meta.dirname, "../../integrations/examples/cedar-review.json"), "utf8"));
    await page.setViewportSize({ width: 375, height: 812 });
    await page.goto(up);
    await page.getByRole("link", { name: "World", exact: true }).click();
    await page.getByRole("button", { name: "Add something" }).click();
    await intake.getByLabel("Describe it").fill("An invented survey.");
    await intake.getByLabel("Name", { exact: true }).fill("Cedar");
    await intake.getByLabel("What kind is it?").fill("work/project");
    await intake.getByLabel(/can happen/).fill("Review");
    await intake.getByLabel(/depend on/).fill("Weather");
    await intake.getByLabel(/want to predict/).fill("When it lands");
    await intake.getByLabel(/evidence/).fill("Mail");
    await intake.getByRole("button", { name: "Add identifier" }).click();
    await intake.getByLabel("Identifier type").selectOption("tracker_id");
    await intake.getByLabel("Identifier value").fill("CED-2");
    await intake.getByLabel("Identifier source").fill("Project log");
    await intake.getByRole("button", { name: "Save draft" }).click();
    await expect(intake).toContainText("CED-2");
    await intake.getByRole("button", { name: "Confirm" }).click();
    await expect(found).toContainText("cedar-survey");
    await expect(found).toContainText("sam@example.com");
    await found.getByLabel("Tie thread to").selectOption("cedar");
    await found.getByRole("button", { name: "Confirm identifier" }).click();
    await expect(found).not.toContainText("cedar-survey");
    await page.goto(new URL("/world/project/cedar", page.url()).href);
    const card = page.getByRole("region", { name: "Record identifiers" });
    await expect(card).toContainText("CED-2");
    await expect(card).toContainText("Project log");
    await expect(card).toContainText("cedar-survey");
    await expect(card).toContainText("sam@example.com");
    const evidence = page.getByRole("region", { name: "Relationship overview" });
    await expect(evidence).toContainText("one section at a time");
    await evidence.getByRole("button", { name: "Add an observation" }).click();
    await expect(evidence.getByLabel("Then", { exact: true })).toHaveValue("");
    await evidence.getByRole("button", { name: "Cancel" }).click();
    await card.getByRole("button", { name: "Remove cedar-survey" }).click();
    await expect(card).not.toContainText("cedar-survey");
    await page.reload();
    await expect(card).toContainText("CED-2");
    await expect(page.locator("main")).not.toContainText("cedar-survey");
    await expect(evidence).not.toContainText("one section at a time");
    expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(375);
  } finally {
    cli(["down"]);
    rmSync(data, { recursive: true, force: true });
  }
});
