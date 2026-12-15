// Read an existing result through the same authenticated screen and checked
// renderer as a person would. No messages, choices or model calls are submitted.
import { execFileSync } from "node:child_process";
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve, extname } from "node:path";
import { parseArgs } from "node:util";
import { chromium } from "@playwright/test";

const usage = `node web/scripts/story.mjs --data FOLDER (--compare ID [--choice N] | --ledger N)
  --out FILE.json|FILE.gif|FILE.mp4 [--plan PLAN.json] [--skin kingdom|office]
  --choice N previews the Nth option shown, starting at 1. It never records a choice.
  --ledger N selects the Nth scored outcome on the current first page, starting at 1.
  Export includes visible names and results. Use an approved folder and a new output path.
  Uses local Chromium. MP4 also requires ffmpeg.`;
const { values: args } = parseArgs({
  options: Object.fromEntries(
    ["data", "compare", "choice", "ledger", "out", "plan", "skin", "help"].map((key) => [
      key,
      { type: key === "help" ? "boolean" : "string" },
    ]),
  ),
});
if (args.help) {
  console.log(usage);
  process.exit(0);
}
if (
  !args.data ||
  !existsSync(join(args.data, "rehearsal.db")) ||
  !args.out ||
  existsSync(args.out) ||
  ![".json", ".gif", ".mp4"].includes(extname(args.out)) ||
  !!args.compare === !!args.ledger ||
  (args.choice !== undefined && (!args.compare || !/^[1-4]$/.test(args.choice))) ||
  (args.compare && !/^[\w-]+$/.test(args.compare)) ||
  (args.ledger && !/^[1-9]\d*$/.test(args.ledger)) ||
  (args.skin && !["kingdom", "office"].includes(args.skin))
) {
  console.error(usage);
  process.exit(2);
}
const cli = process.env.REHEARSAL_BIN || resolve(import.meta.dirname, "../../target/debug/rehearsal");
const tmp = mkdtempSync(join(tmpdir(), "rehearsal-story-"));
let browser;
let reason = "Check that the app is built and the approved folder opens.";
try {
  // Never write the private sign-in URL or process output to a log.
  const output = execFileSync(cli, ["--data", args.data, "up"], {
    encoding: "utf8",
    stdio: ["ignore", "pipe", "pipe"],
  });
  const url = new URL(output.match(/^Open the screens: (\S+)/m)?.[1] ?? "");
  if (url.hostname !== "127.0.0.1" || url.protocol !== "http:") throw Error();
  reason = "Install the Playwright Chromium browser in web first.";
  browser = await chromium.launch();
  const page = await browser.newPage({ reducedMotion: "reduce", serviceWorkers: "block" });
  await page.route("**/*", (route) => {
    const request = route.request();
    return new URL(request.url()).origin === url.origin && request.method() === "GET"
      ? route.continue()
      : route.abort();
  });
  reason = "No matching story. Check the result, release and selected folder.";
  await page.goto(url.href);
  await page.waitForURL((u) => !u.searchParams.has("token"));
  await page.goto(new URL(args.compare ? "/s/" + args.compare : "/ledger", url.origin).href);
  const target = args.compare
    ? page.locator(".story-watch")
    : page.locator(".story-score").nth(Number(args.ledger) - 1);
  if (args.choice) {
    await target.waitFor({ timeout: 15000 });
    reason = "That option is unavailable. Check the order in Explore a choice.";
    const options = page.getByRole("radiogroup", { name: "Explore a choice" }).getByRole("radio");
    if (Number(args.choice) > (await options.count())) throw Error();
    await options.nth(Number(args.choice) - 1).check();
  }
  await target.click({ timeout: 15000 });
  const dialog = page.getByRole("dialog", { name: "Rehearsal story" });
  await dialog.getByText("Storyboard", { exact: true }).click();
  const editor = dialog.getByLabel("Storyboard JSON");
  await page.waitForFunction(() => !!document.querySelector("dialog[open] textarea")?.value);
  reason = "Storyboard does not match this result. Export a fresh JSON plan.";
  if (args.plan) {
    const input = readFileSync(args.plan, "utf8");
    if (input.length > 2048) throw Error();
    await editor.fill(input);
    await dialog.getByRole("button", { name: "Apply plan" }).click();
    if (await dialog.getByRole("alert").count()) throw Error();
  }
  if (args.skin) await dialog.getByLabel("Skin").selectOption(args.skin);
  let data = await editor.inputValue();
  if (extname(args.out) !== ".json") {
    reason = "The result changed or the local GIF export failed.";
    const downloading = page.waitForEvent("download", { timeout: 60000 });
    await dialog.getByRole("button", { name: "Save GIF" }).click();
    const gif = join(tmp, "story.gif");
    await (await downloading).saveAs(gif);
    if (extname(args.out) === ".mp4") {
      reason = "MP4 needs ffmpeg with libx264. Use .gif to export without ffmpeg.";
      const movie = join(tmp, "story.mp4");
      execFileSync(
        "ffmpeg",
        [
          "-v",
          "error",
          "-i",
          gif,
          "-an",
          "-vf",
          "fps=24,scale=960:540:flags=neighbor",
          "-pix_fmt",
          "yuv420p",
          "-c:v",
          "libx264",
          "-movflags",
          "+faststart",
          movie,
        ],
        { stdio: "ignore" },
      );
      data = readFileSync(movie);
    } else data = readFileSync(gif);
  }
  reason = "Choose a writable, unused output path.";
  writeFileSync(args.out, data, { flag: "wx", mode: 0o600 });
  console.log("Saved locally. The local Rehearsal server stays open.");
} catch {
  console.error(reason);
  process.exitCode = 1;
} finally {
  await browser?.close();
  rmSync(tmp, { recursive: true, force: true });
}
