import { expect } from "@playwright/test";
import { rmSync } from "node:fs";

/**
 * Remove a folder a server has just let go of. `down` returns once the folder's lock is
 * free, and a run set still being played may write for a moment after that, so a removal
 * can find the folder filled again (ENOTEMPTY). Node rounds the wait between tries down to
 * whole seconds: under 1000 ms the first tries follow at once, and five of them are over
 * in about 60 ms.
 */
export function removeFolder(folder: string) {
  rmSync(folder, { recursive: true, force: true, maxRetries: 5, retryDelay: 1000 });
}

/**
 * Wait until every scheduled job has run once. All of them are due at a folder's first
 * start. One that runs between the two asks of an erasure, such as the snapshot, changes
 * what would go, and then the server rightly erases nothing. `status` prints what
 * `rehearsal status` says: a job that has run has a last run there.
 */
export async function everyJobRan(status: () => string | Promise<string>) {
  const jobs = async () => (await status()).split("\n").filter((l) => /^ {2}\S+ {2}every /.test(l));
  await expect
    .poll(async () => (await jobs()).filter((l) => !l.includes("  last run ")), { timeout: 120_000 })
    .toEqual([]);
  // Lines this no longer reads would pass as none waiting.
  expect(await jobs()).toContainEqual(expect.stringMatching(/^ {2}snapshot {2}every .* {2}last run /));
}
