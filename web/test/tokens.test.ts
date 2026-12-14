// Sentence 3: one token file; light and dark use the same names; no second palette.
// Done-when 4: text contrast is at least 4.5 to 1 in both themes, over the token file.
import { describe, expect, it } from "vitest";
import { readFileSync, readdirSync, statSync } from "node:fs";
import { join, relative } from "node:path";

const root = join(import.meta.dirname, "..");
const tokensPath = join(root, "src/styles/tokens.css");
const css = readFileSync(tokensPath, "utf8").replace(/\/\*[\s\S]*?\*\//g, "");

function block(selector: RegExp): Record<string, string> {
  const m = css.match(selector);
  if (!m) throw new Error(`no block ${selector}`);
  const out: Record<string, string> = {};
  for (const d of m[1].matchAll(/--([\w-]+)\s*:\s*([^;]+);/g)) out[d[1]] = d[2].trim();
  return out;
}
const light = block(/(?:^|\n):root\s*\{([^}]*)\}/);
const darkMedia = block(/:root:not\(\[data-theme="light"\]\)\s*\{([^}]*)\}/);
const darkAttr = block(/:root\[data-theme="dark"\]\s*\{([^}]*)\}/);
const dark = { ...light, ...darkAttr };

const isColour = (v: string) => /^#[0-9a-f]{6}$/i.test(v);
function lum(hex: string) {
  const c = [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16) / 255).map((v) => (v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4));
  return 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
}
export function contrast(a: string, b: string) {
  const x = lum(a), y = lum(b);
  return (Math.max(x, y) + 0.05) / (Math.min(x, y) + 0.05);
}

// Every pair the screens set text in. Text tokens on every surface they sit on; the
// accent button; the pressed toggle and the tooltip (surface on ink); quotes on mark.
const TEXT = ["ink", "ink-2", "ink-3", "accent"];
const GROUND = ["paper", "surface", "surface-2", "accent-wash"];
const PAIRS: Array<[string, string]> = [
  ...TEXT.flatMap((t) => GROUND.map((g) => [t, g] as [string, string])),
  ["ink", "mark"],
  ["accent-ink", "accent"],
  ["surface", "ink"],
];

describe("token file", () => {
  it("light and dark define the same colour names, and nothing else", () => {
    const lightColours = Object.keys(light).filter((k) => isColour(light[k])).sort();
    const darkColours = Object.keys(dark).filter((k) => isColour(dark[k])).sort();
    expect(darkColours).toEqual(lightColours);
    for (const k of Object.keys(darkAttr)) expect(light, `dark adds a name light lacks: ${k}`).toHaveProperty(k);
  });

  it("the system dark theme and the chosen dark theme are the same palette", () => {
    expect(darkMedia).toEqual(darkAttr);
  });

  for (const [name, theme] of [["light", light], ["dark", dark]] as const) {
    it(`${name}: text contrast is at least 4.5 to 1`, () => {
      const low = PAIRS.map(([fg, bg]) => ({ fg, bg, ratio: contrast(theme[fg], theme[bg]) })).filter((p) => p.ratio < 4.5);
      expect(low.map((p) => `${p.fg} on ${p.bg}: ${p.ratio.toFixed(2)}`)).toEqual([]);
    });
  }
});

describe("colours live only in the token file", () => {
  function walk(dir: string): string[] {
    return readdirSync(dir).flatMap((n) => {
      const p = join(dir, n);
      return statSync(p).isDirectory() ? walk(p) : [p];
    });
  }
  const files = [...walk(join(root, "src")), join(root, "index.html")].filter((f) => /\.(css|tsx?|html)$/.test(f) && f !== tokensPath);
  const LITERAL = /#[0-9a-fA-F]{3,8}\b(?![\w-])|\b(?:rgba?|hsla?|hwb|lab|lch|oklab|oklch)\(|:\s*(?:white|black|red|green|blue|gray|grey|yellow|orange|purple|pink)\b/;

  it("no colour is written outside tokens.css", () => {
    const hits: string[] = [];
    for (const f of files) {
      readFileSync(f, "utf8").split("\n").forEach((line, i) => {
        const code = line.replace(/\/\/.*$|\/\*.*?\*\//g, "");
        if (LITERAL.test(code)) hits.push(`${relative(root, f)}:${i + 1}: ${line.trim()}`);
      });
    }
    expect(hits).toEqual([]);
  });
});

describe("Ark design system", () => {
  it("keeps the navigational rail and the main action readable", () => {
    const rail = block(/\.app\s*\{([^}]*)\}/);
    for (const fg of ["rail-ink", "rail-type", "starlight", "rose", "emerald"]) {
      for (const bg of ["midnight", "rail-hover"]) expect(contrast(rail[fg],rail[bg])).toBeGreaterThanOrEqual(4.5);
    }
  });
  it("keeps the gold, mint and provenance labels readable in both modes", () => {
    for (const palette of [light,dark]) {
      for (const text of ["gold","mint","observed","assumption"]) {
        expect(palette[text]).toMatch(/^#[0-9a-f]{6}$/);
        for (const surface of GROUND) expect(contrast(palette[text],palette[surface])).toBeGreaterThanOrEqual(4.5);
      }
    }
  });
});
