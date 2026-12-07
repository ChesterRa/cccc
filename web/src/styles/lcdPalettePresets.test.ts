import { describe, expect, it } from "vite-plus/test";
import { readFileSync } from "node:fs";
import { fileURLToPath, URL as NodeURL } from "node:url";

const css = readFileSync(fileURLToPath(new NodeURL("./lcd.css", import.meta.url)), "utf8");
const chatCss = readFileSync(
  fileURLToPath(new NodeURL("./chatMessage.css", import.meta.url)),
  "utf8",
);

type Tokens = Record<string, string>;

/** Every `--lcd-*: #hex` set by blocks whose selector is exactly `selector`. */
function block(selector: string): Tokens {
  const tokens: Tokens = {};
  let at = css.indexOf(`${selector} {`);
  expect(at, selector).toBeGreaterThanOrEqual(0);
  while (at >= 0) {
    const body = css.slice(css.indexOf("{", at) + 1, css.indexOf("}", at));
    for (const [, name, value] of body.matchAll(/--lcd-([\w-]+):\s*(#[0-9a-f]{6});/gi))
      tokens[name] = value.toLowerCase();
    at = css.indexOf(`${selector} {`, at + 1);
  }
  return tokens;
}

const toLinear = (c: number) => (c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4);
const fromLinear = (c: number) => (c <= 0.0031308 ? c * 12.92 : 1.055 * c ** (1 / 2.4) - 0.055);
const channels = (hex: string) => [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16) / 255);

function luminance(hex: string) {
  const [r, g, b] = channels(hex).map(toLinear);
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

function contrast(a: string, b: string) {
  const [hi, lo] = [luminance(a), luminance(b)].sort((x, y) => y - x);
  return (hi + 0.05) / (lo + 0.05);
}

function toOklab(hex: string) {
  const [r, g, b] = channels(hex).map(toLinear);
  const l = Math.cbrt(0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b);
  const m = Math.cbrt(0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b);
  const s = Math.cbrt(0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b);
  return [
    0.2104542553 * l + 0.793617785 * m - 0.0040720468 * s,
    1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s,
    0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s,
  ];
}

function fromOklab([L, a, b]: number[]) {
  const l = (L + 0.3963377774 * a + 0.2158037573 * b) ** 3;
  const m = (L - 0.1055613458 * a - 0.0638541728 * b) ** 3;
  const s = (L - 0.0894841775 * a - 1.291485548 * b) ** 3;
  const rgb = [
    4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
    -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
    -0.0041960863 * l - 0.7034186147 * m + 1.707614701 * s,
  ];
  return `#${rgb
    .map((v) =>
      Math.round(fromLinear(Math.min(1, Math.max(0, v))) * 255)
        .toString(16)
        .padStart(2, "0"),
    )
    .join("")}`;
}

/** color-mix(in oklab, colour share, ground), as the mention and task chips draw it. */
function mix(colour: string, share: number, ground: string) {
  const [x, y] = [toOklab(colour), toOklab(ground)];
  return fromOklab(x.map((v, i) => v * share + y[i] * (1 - share)));
}

const NAMES = Array.from({ length: 8 }, (_, i) => `name-${i}`);

/** The text and line pairs the default palettes were checked on, as contrast ratios. */
function measure(t: Tokens, chip: number, taskChip: number) {
  const min = (values: number[]) => Math.min(...values);
  return {
    ink: contrast(t.ink, t["panel-2"]),
    inkStrong: contrast(t["ink-strong"], t["panel-2"]),
    dim: contrast(t.dim, t["panel-2"]),
    muted: contrast(t.muted, t["panel-2"]),
    mutedOnBg: contrast(t.muted, t.bg),
    mutedOnRaised: contrast(t.muted, t.raised),
    names: min(NAMES.map((n) => contrast(t[n], t["panel-2"]))),
    link: contrast(t.link, t["panel-2"]),
    rule: contrast(t.rule, t.panel),
    ruleStrong: contrast(t["rule-strong"], t.panel),
    sideInk: contrast(t.ink, t.side),
    sideMuted: contrast(t.muted, t.side),
    selectedRow: contrast(t.ink, t["sel-soft"]),
    codeInk: contrast(t.ink, t["code-bg"]),
    codeDim: contrast(t.dim, t["code-bg"]),
    codeLink: contrast(t.link, t["code-bg"]),
    codeRule: contrast(t["rule-strong"], t["code-bg"]),
    primaryLabel: contrast(t["sel-fg"], t["sel-bg"]),
    dangerLabel: contrast(t["sel-fg"], t.danger),
    dangerOnGround: contrast(t.bg, t.danger),
    waitBadge: contrast(t["on-wait"], t.wait),
    chipAll: contrast(t.ink, mix(t.ink, chip, t.bg)),
    chipGroup: contrast(t.link, mix(t.link, chip, t.bg)),
    chipName: min(NAMES.map((n) => contrast(t[n], mix(t[n], chip, t.bg)))),
    chipTask: contrast(t.dim, mix(t.dim, taskChip, t.bg)),
  };
}

const THEMES = {
  light: {
    base: ':root[data-ui-style="lcd"]',
    preset: (id: string) => `:root[data-ui-style="lcd"]:not(.dark)[data-lcd-palette-light="${id}"]`,
    grounds: { gray: "#f1f1f1", blue: "#e5eaee" },
  },
  dark: {
    base: ':root[data-ui-style="lcd"].dark',
    preset: (id: string) => `:root[data-ui-style="lcd"].dark[data-lcd-palette-dark="${id}"]`,
    grounds: { gray: "#181818", blue: "#25282b" },
  },
} as const;

describe("LCD palette presets", () => {
  it("draws mention and task chips at the shares this check uses", () => {
    for (const share of ["--mention) 20%", "--mention) 24%", "--lcd-dim) 13%", "--lcd-dim) 16%"])
      expect(chatCss).toContain(share);
  });

  for (const [theme, spec] of Object.entries(THEMES)) {
    const [chip, taskChip] = theme === "dark" ? [0.24, 0.16] : [0.2, 0.13];
    const defaults = block(spec.base);
    const floor = measure(defaults, chip, taskChip);

    for (const [id, ground] of Object.entries(spec.grounds)) {
      const own = block(spec.preset(id));
      const tokens = { ...defaults, ...own };

      it(`${theme} ${id}: sets only palette tokens the default defines, on its agreed ground`, () => {
        expect(own.bg).toBe(ground);
        expect(Object.keys(own).filter((name) => !(name in defaults))).toEqual([]);
      });

      it(`${theme} ${id}: keeps every checked pair within 0.02 of the default contrast`, () => {
        const values = measure(tokens, chip, taskChip);
        const below = Object.entries(values)
          .filter(([name, value]) => value < floor[name as keyof typeof floor] - 0.02)
          .map(
            ([name, value]) =>
              `${name} ${value.toFixed(2)} < ${floor[name as keyof typeof floor].toFixed(2)}`,
          );
        expect(below).toEqual([]);
      });

      it(`${theme} ${id}: keeps panels, raised surfaces and selection apart from the ground`, () => {
        for (const surface of ["panel", "panel-2", "raised", "side", "sel-soft", "code-bg"])
          expect(contrast(tokens[surface], tokens.bg), surface).toBeGreaterThan(1.05);
        expect(tokens.raised).not.toBe("#ffffff");
        expect(new Set([tokens.ink, tokens["ink-strong"], tokens.dim, tokens.muted]).size).toBe(4);
      });
    }
  }
});
