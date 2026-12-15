import { interval, names, type Expression, type Story } from "./story";
import { percent } from "../screens/decision/shared";

export const W = 480,
  H = 270,
  seconds = 3;
export type Art = Awaited<ReturnType<typeof loadArt>>;

export async function loadArt(host: HTMLElement) {
  const css = getComputedStyle(host);
  const color = (name: string) => css.getPropertyValue("--" + name).trim();
  const load = async (name: string) => {
    const img = new Image();
    img.src = "/pixel/" + name + ".png";
    await img.decode();
    return img;
  };
  const [bay, dial] = await Promise.all([load("harbor"), load("ark-timekeeper"), document.fonts.ready]);
  return {
    bay,
    dial,
    night: color("midnight"),
    paper: color("rail-ink"),
    soft: color("rail-type"),
    gold: color("starlight"),
    mint: color("emerald"),
    pink: color("rose"),
    panel: color("rail-hover"),
    rim: color("rail-rim"),
    face: color("f-display"),
    mono: color("f-mono"),
  };
}

// One pixel grid, no wall clock, network requests or random draws while painting.
// The animation and the exported GIF both call this function with an absolute time.
export function paint(g: CanvasRenderingContext2D, art: Art, story: Story, time: number) {
  const index = Math.min(story.scenes.length - 1, Math.floor(time / seconds));
  const s = story.scenes[index],
    office = story.skin === "office";
  const t = Math.max(0, Math.min(1, time / seconds - index));
  const { night, paper, soft, gold, mint, pink, panel, rim } = art;
  const accent = s.simulated ? mint : gold;
  function box(x: number, y: number, w: number, h: number, c: string) {
    g.fillStyle = c;
    g.fillRect(Math.round(x), Math.round(y), w, h);
  }
  function label(
    text: string,
    x: number,
    y: number,
    size: number,
    c: string,
    max = 428,
    align: CanvasTextAlign = "center",
    mono = false,
  ) {
    g.font = (mono ? "500 " : "680 ") + size + "px " + (mono ? art.mono : art.face);
    g.textAlign = align;
    g.fillStyle = c;
    const str = text.replace(/\s+/g, " ").trim();
    let end = Math.min(str.length, 120);
    while (end > 1 && g.measureText(str.slice(0, end) + (end < str.length ? "…" : "")).width > max) end--;
    g.fillText(str.slice(0, end) + (end < str.length ? "…" : ""), x, y);
  }
  function lines(text: string, y: number, size: number, c: string, max: number, n = 2) {
    g.font = "680 " + size + "px " + art.face;
    const words = text.trim().split(/\s+/);
    for (let i = 0; i < n && words.length; i++) {
      let row = words.shift()!;
      while (words.length && (i === n - 1 || g.measureText(row + " " + words[0]).width <= max))
        row += " " + words.shift();
      label(row, 240, y + i * (size + 3), size, c, max);
    }
  }
  function plate(x: number, y: number, w: number, h: number, stroke: string, fill = night) {
    const d = office ? 1 : 8;
    g.beginPath();
    g.moveTo(x + d, y);
    g.lineTo(x + w - d, y);
    g.lineTo(x + w, y + d);
    g.lineTo(x + w, y + h - d);
    g.lineTo(x + w - d, y + h);
    g.lineTo(x + d, y + h);
    g.lineTo(x, y + h - d);
    g.lineTo(x, y + d);
    g.closePath();
    g.fillStyle = fill;
    g.fill();
    g.lineWidth = 2;
    g.strokeStyle = stroke;
    g.stroke();
  }
  function person(x: number, y: number, id: string, c: string, expression: Expression) {
    // Initials are labels. Expressions describe the recorded state, never a personality.
    box(x - 21, y + 30, 16, 12, night);
    box(x + 5, y + 30, 16, 12, night);
    box(x - 24, y + 40, 19, 5, c);
    box(x + 5, y + 40, 19, 5, c);
    box(x - 25, y + 9, 50, 28, night);
    box(x - 20, y + 11, 40, 24, c);
    box(x - 26, y + 14, 5, 15, c);
    box(x + 21, y + 14, 5, 15, c);
    box(x - 26, y + 27, 6, 6, paper);
    box(x + 20, y + 27, 6, 6, paper);
    box(x - 17, y - 21, 34, 34, night);
    box(x - 14, y - 18, 28, 28, paper);
    for (const dx of [-8, 6]) box(x + dx, y - 7, 3, expression === "waiting" ? 1 : 4, night);
    box(x - 5, y + 3, 10, 2, night);
    if (expression === "yes" || expression === "no")
      for (const dx of [-7, 5]) box(x + dx, y + (expression === "yes" ? 0 : 5), 2, 3, night);
    if (expression === "unknown") label("?", x + 26, y - 15, 16, gold);
    if (office) {
      box(x - 17, y - 23, 34, 9, c);
      box(x - 5, y + 11, 10, 4, paper);
    } else {
      box(x - 19, y - 20, 38, 7, c);
      box(x - 14, y - 25, 28, 5, c);
      box(x - 9, y - 29, 18, 4, c);
      box(x - 2, y - 22, 4, 4, gold);
    }
    label(id, x, y + 29, 12, night, 34);
  }
  function clock(x: number, y: number, r: number) {
    g.beginPath();
    g.arc(x, y, r, 0, Math.PI * 2);
    g.fillStyle = night;
    g.fill();
    g.strokeStyle = gold;
    g.lineWidth = 2;
    g.stroke();
    for (let i = 0; i < 12; i++)
      box(x + Math.sin((i * Math.PI) / 6) * (r - 4) - 1, y - Math.cos((i * Math.PI) / 6) * (r - 4) - 1, 2, 2, paper);
    for (const [angle, length, c] of [
      [t * Math.PI * 2, r - 7, mint],
      [Math.PI * 0.65, r * 0.5, gold],
    ] as const) {
      for (let i = 0; i <= length; i++) box(x + i * Math.sin(angle) - 1, y - i * Math.cos(angle) - 1, 2, 2, c);
    }
    box(x - 2, y - 2, 4, 4, paper);
  }
  g.save();
  g.imageSmoothingEnabled = false;
  box(0, 0, W, H, night);
  if (office) {
    box(0, 58, 480, 144, panel);
    for (let i = 0; i < 8; i++) {
      box(6 + i * 60, 66, 50, 108, rim);
      box(9 + i * 60, 69, 44, 102, night);
      box(30 + i * 60, 70, 2, 102, rim);
      box(9 + i * 60, 113, 44, 2, rim);
    }
    box(0, 185, 480, 12, rim);
  } else {
    g.drawImage(art.bay, 0, 0);
    box(0, 0, W, H, night + "6e");
    for (let i = 0; i < 20; i++) box((i * 123 + 20 * t) % 480, 178 - ((i * 71 + 22 * t) % 99), 2, 2, gold);
  }
  const gradient = g.createLinearGradient(0, 0, 0, H);
  gradient.addColorStop(0, night);
  gradient.addColorStop(0.35, night + "9c");
  gradient.addColorStop(0.58, night + "49");
  gradient.addColorStop(0.8, night + "ee");
  gradient.addColorStop(1, night);
  g.fillStyle = gradient;
  g.fillRect(0, 0, W, H);
  if (s.simulated) plate(5, 5, 470, 260, mint, "transparent");
  label(
    names[s.kind].toUpperCase() + "   /   " + (index + 1) + " OF " + story.scenes.length,
    240,
    29,
    12,
    accent,
    410,
    "center",
    true,
  );
  lines(s.title, 56, 20, paper, 423);
  if (s.bars) {
    const compare = s.kind === "comparison";
    s.bars.forEach((b, i) => {
      const y = 91 + i * 32;
      plate(27, y, 426, 27, compare ? mint : rim, night);
      if (compare) box(30, y + 23, Math.round(420 * b.share * Math.min(1, t * 4)), 2, mint);
      if (compare && b.label.length > 28 && b.label.includes(" ")) {
        const cut = b.label.lastIndexOf(" ", 29);
        label(b.label.slice(0, cut), 39, y + 11, 11, paper, 201, "left");
        label(b.label.slice(cut + 1), 39, y + 22, 11, paper, 201, "left");
      } else label(b.label, 39, y + 18, 13, paper, compare ? 201 : 391, "left");
      if (compare)
        label(percent(b.share) + "%  " + interval(b) + "  n=" + b.n, 440, y + 18, 12, mint, 196, "right", true);
    });
    label(s.caption, 240, 244, 12, soft);
  } else {
    if (s.kind === "real") {
      // Only the saved forecast has a green frame. The right side is an observation.
      plate(22, 96, 207, 95, mint);
      label("FORECAST", 125, 122, 12, mint, 175, "center", true);
      label(s.left!, 125, 162, 24, paper, 172);
      box(248, 96, 211, 95, night + "dc");
      label("RECORDED", 353, 122, 12, gold, 181, "center", true);
      label(s.right!, 353, 161, 18, paper, 190);
      person(241, 140, "", gold, s.expression ?? "neutral");
    } else if (s.kind === "record") {
      plate(184, 94, 112, 97, gold, panel);
      box(196, 101, 88, 81, paper);
      for (let j = 0; j < 4; j++) box(207, 113 + j * 12, Math.round((62 - j * 6) * Math.min(1, t * 3)), 3, rim);
      box(248, 150, 24, 24, pink);
      box(253, 155, 14, 14, night);
      box(258, 160, 4, 4, gold);
    } else if (s.kind === "choice" || s.kind === "score") {
      // Neutral balance, never a winning badge for a tie or a withheld pick.
      plate(153, 131, 174, 12, accent, panel);
      box(236, 120, 8, 69, gold);
      box(208, 187, 64, 6, gold);
      for (const x of [165, 315]) {
        box(x - 1, 144, 2, 24, accent);
        box(x - 28, 168, 56, 4, accent);
        box(x - 21, 172, 42, 6, accent);
      }
      clock(240, 118, 30);
    } else if (s.kind === "assumption" && !office) {
      const frame = Math.min(11, Math.floor(t * 12));
      g.drawImage(art.dial, frame * 240, 0, 240, 240, 180, 83, 120, 120);
    } else if (s.prop === "table") {
      person(159, 133, "You", gold, "neutral");
      person(321, 133, story.initials, pink, "waiting");
      plate(133, 162, 214, 24, gold, panel);
      box(227, 164, 26, 15, paper);
      box(231, 168, 17, 2, night);
      label("?", 240, 125, 28, gold);
    } else if (s.kind === "rehearsal" && s.prop !== "clock") {
      person(87, 144, "You", gold, "neutral");
      person(393, 144, story.initials, pink, "waiting");
      const p = Math.min(1, t * 1.35),
        x = 116 + p * 245,
        y = 141 - 32 * Math.sin(p * Math.PI);
      for (let k = 0; k < 20 * p; k++) box(116 + k * 12, 141 - 32 * Math.sin((k * Math.PI) / 20), 4, 2, paper);
      if (s.prop === "lantern") {
        box(x - 5, y - 21, 10, 10, night);
        box(x - 13, y - 14, 26, 31, night);
        box(x - 9, y - 11, 18, 23, gold);
        box(x - 5, y - 7, 10, 15, paper);
        box(x - 12, y + 13, 24, 3, pink);
      } else if (s.prop === "bird") {
        for (let j = 0; j < 13; j++) {
          box(x - 16 + j * 2, y - 1, 2, Math.max(2, 12 - j), paper);
          box(x - j, y - 1 - j * Math.sin(16 * t), 3, 4, mint);
        }
        box(x + 8, y - 3, 7, 6, paper);
        box(x + 15, y, 5, 2, gold);
      } else {
        box(x - 19, y - 13, 38, 26, night);
        box(x - 17, y - 11, 34, 22, paper);
        for (let i = 0; i < 17; i++) box(x - 17 + 2 * i, y - 10 + Math.min(i, 16 - i), 2, 2, rim);
        box(x - 3, y - 3, 6, 6, pink);
      }
      if (p === 1) label("…", 393, 106, 19, gold);
    } else {
      clock(240, 141, 43);
    }
    lines(s.caption, 216, 13, paper, 427, 3);
  }
  g.restore();
}
