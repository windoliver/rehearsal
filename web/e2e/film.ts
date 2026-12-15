import type { Locator, Page, TestInfo } from "@playwright/test";
import { writeFileSync } from "node:fs";

/**
 * A captioned walkthrough in docs/media/demos. Each step does what its caption says and checks
 * it on the running app. Recording (REHEARSAL_RECORD_DEMOS=1) or a guided replay
 * (REHEARSAL_GUIDED_REPLAY=1) keeps each step on screen long enough to read it. A recording
 * also saves when each step started, so the video can be cut to the captions.
 */
export type Mark = {
  label: string;
  caption: string;
  /** Milliseconds after the first frame: the action starts, its result shows, the step ends. */
  start: number;
  shown: number;
  end: number;
  /** The area worth a closer look, in page pixels. */
  focus?: { x: number; y: number; width: number; height: number };
};

export async function film(page: Page, info: TestInfo) {
  const recording = process.env.REHEARSAL_RECORD_DEMOS === "1";
  const paced = recording || process.env.REHEARSAL_GUIDED_REPLAY === "1";
  const marks: Mark[] = [];
  let zero = Date.now();
  if (recording) {
    // A plain magenta page lines the clock up with the video: the recording's clock starts
    // where it ends. It keeps painting, since the browser sends no frame of a still page.
    await page.setContent('<body style="margin:0;height:100vh;background:#ff00ff"><i style="display:block;width:2px;height:2px"></i></body>');
    await page.evaluate(() => {
      const dot = document.querySelector("i")!;
      const paint = (t: number) => {
        dot.style.background = Math.trunc(t / 40) % 2 ? "#fe00fe" : "#ff00ff";
        requestAnimationFrame(paint);
      };
      requestAnimationFrame(paint);
    });
    await page.waitForTimeout(2500);
    await page.evaluate(() => {
      document.body.innerHTML = "";
      document.body.style.background = "#110d1b";
    });
    zero = Date.now();
  }
  return {
    /** Do and check one step. It stays on screen for about `seconds` when paced. */
    async step(label: string, caption: string, act: () => Promise<void>, options: { seconds?: number; focus?: Locator } = {}) {
      const start = Date.now() - zero;
      await act();
      const shown = Date.now() - zero;
      const box = recording && options.focus ? await options.focus.boundingBox() : null;
      if (paced) await page.waitForTimeout((options.seconds ?? 3.4) * 1000);
      marks.push({ label, caption, start, shown, end: Date.now() - zero, ...(box ? { focus: box } : {}) });
    },
    /** A pause without a caption of its own, such as a page settling. */
    async hold(seconds: number) {
      if (paced) await page.waitForTimeout(seconds * 1000);
    },
    /** Keep the marks beside the video. */
    save() {
      if (recording) writeFileSync(info.outputPath("marks.json"), JSON.stringify(marks, null, 1));
    },
  };
}
