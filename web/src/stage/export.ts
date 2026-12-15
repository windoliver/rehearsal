import { applyPalette, GIFEncoder, quantize } from "gifenc";
import { paint, seconds, W, H, type Art } from "./paint";
import type { Story } from "./story";

export async function renderGif(story: Story, art: Art, signal: AbortSignal) {
  const canvas = document.createElement("canvas");
  canvas.width = W;
  canvas.height = H;
  const ctx = canvas.getContext("2d", { willReadFrequently: true })!;
  const gif = GIFEncoder();
  const fps = 8;
  for (let i = 0; i < seconds * story.scenes.length * fps; i++) {
    signal.throwIfAborted();
    paint(ctx, art, story, i / fps);
    const rgba = ctx.getImageData(0, 0, W, H).data;
    const palette = quantize(rgba, 256);
    gif.writeFrame(applyPalette(rgba, palette), W, H, { palette, delay: i % 2 ? 130 : 120, repeat: -1 });
    if (i % 4 === 0) await new Promise((resolve) => setTimeout(resolve, 0));
  }
  gif.finish();
  return new Blob([new Uint8Array(gif.bytes())], { type: "image/gif" });
}
