import { defineConfig, devices } from "@playwright/test";
import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

// A server keeps its data folder's key in the system keychain (package 6.3). Every
// server these tests start keeps it as a file in a scratch folder instead, so no test
// touches this computer's keychain.
process.env.REHEARSAL_KEYCHAIN ??= mkdtempSync(join(tmpdir(), "rehearsal-keychain-"));
// Nor does a test ask this computer's Claude Code who is signed in, or start it.
process.env.REHEARSAL_CLAUDE ??= join(import.meta.dirname, "../crates/server/tests/fixtures/fake-claude");
process.env.REHEARSAL_CLAUDE_OTHER ??= join(process.env.REHEARSAL_KEYCHAIN, "no-other-claude");

// The screens served by the app's own server (package 2.4), on real data: each test
// starts the example server `live_screens` (crates/server/examples) on a fresh data
// folder and a free port on 127.0.0.1, so runs in other worktrees never clash. Build it
// and the screens first: `npm run build`, then `cargo build -p server --example
// live_screens` (the binary embeds dist/).
export default defineConfig({
  testDir: "e2e",
  testMatch: /live\.spec\.ts/,
  fullyParallel: true,
  workers: 2,
  reporter: [["list"]],
  forbidOnly: true,
  use: {
    ...devices["Desktop Chrome"],
    viewport: { width: 1280, height: 900 },
    trace: "off",
    ...(process.env.REHEARSAL_GUIDED_REPLAY === "1" ? {
      headless: process.env.CI === "true",
      launchOptions: { slowMo: 450 },
    } : {}),
    ...(process.env.REHEARSAL_RECORD_DEMOS === "1" ? {
      video: { mode: "on" as const, size: { width: 1280, height: 900 } },
      launchOptions: { slowMo: 260 },
    } : {}),
  },
});
