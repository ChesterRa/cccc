// @vitest-environment happy-dom
import { expect, it } from "vite-plus/test";
import { readFileSync } from "node:fs";
import { fileURLToPath, URL as NodeURL } from "node:url";
const css = readFileSync(fileURLToPath(new NodeURL("./lcd.css", import.meta.url)), "utf8");

// Only the run triangle takes a colour of its own, defined for both themes; every other
// state is told apart by its shape alone.
it("colours the run symbol alone, in both themes", () => {
  const style = document.createElement("style");
  style.textContent = css;
  document.head.append(style);
  try {
    const rules = [...style.sheet!.cssRules].filter(
      (item): item is CSSStyleRule => "selectorText" in item,
    );
    const rule = (selector: string) => rules.find((item) => item.selectorText === selector);
    expect(rule(':root[data-ui-style="lcd"]')?.style.getPropertyValue("--lcd-run")).toBeTruthy();
    // The running triangle is plain white in the dark theme, a step above the other
    // symbols' ink, never a hue.
    expect(
      rule(':root[data-ui-style="lcd"].dark')?.style.getPropertyValue("--lcd-run").trim(),
    ).toBe("#ffffff");
    const coloured = rules.filter(
      (item) => item.selectorText.includes(".lcd-group-symbol") && item.style.color,
    );
    expect(coloured.map((item) => [item.selectorText, item.style.color])).toEqual([
      [':root[data-ui-style="lcd"] .lcd-group-symbol[data-lcd-shape="run"]', "var(--lcd-run)"],
    ]);
  } finally {
    style.remove();
  }
});

it("scopes sidebar sub-line and inactive name fading strictly to sidebar rows without touching .lcd-group-symbol", () => {
  const style = document.createElement("style");
  style.textContent = css;
  document.head.append(style);
  try {
    const rules = [...style.sheet!.cssRules].filter(
      (item): item is CSSStyleRule => "selectorText" in item,
    );
    const hiddenSymbols = rules.filter(
      (item) =>
        item.selectorText.includes(".lcd-group-symbol") &&
        (item.style.visibility === "hidden" || item.style.display === "none"),
    );
    expect(hiddenSymbols).toEqual([]);

    const rootRule = rules.find((item) => item.selectorText === ':root[data-ui-style="lcd"]');
    const jaRootRule = rules.find(
      (item) => item.selectorText === ':root[data-ui-style="lcd"]:lang(ja)',
    );
    const propFont = rootRule?.style.getPropertyValue("--lcd-font-proportional") || "";
    const jaPropFont = jaRootRule?.style.getPropertyValue("--lcd-font-proportional") || "";
    expect(propFont).toContain("IBM Plex Sans");
    expect(propFont).toContain("Yu Gothic");
    expect(jaPropFont).toContain("IBM Plex Sans");
    expect(jaPropFont.indexOf("CJK JP")).toBeGreaterThanOrEqual(0);
    expect(jaPropFont.indexOf("CJK JP")).toBeLessThan(jaPropFont.indexOf("CJK SC"));
    expect(jaPropFont).toContain("PingFang SC");

    const sublineRules = rules.filter((item) =>
      item.selectorText.includes("[data-sidebar-group-subline]"),
    );
    expect(sublineRules).toHaveLength(2);
    expect(
      sublineRules.some(
        (item) =>
          !item.selectorText.includes(".glass-group-item-active") &&
          item.style.color === "var(--lcd-muted)" &&
          item.style.opacity === "1" &&
          item.style.fontFamily === "var(--lcd-font-proportional)",
      ),
    ).toBe(true);
    expect(
      sublineRules.some(
        (item) =>
          item.selectorText.includes(".glass-group-item-active[data-sidebar-group-row]") &&
          item.style.color === "inherit" &&
          item.style.opacity === "0.72",
      ),
    ).toBe(true);

    const fadeRules = rules.filter(
      (item) => item.selectorText.includes("[data-sidebar-group-name]") && item.style.opacity,
    );
    expect(fadeRules.length).toBe(4);
    expect(
      fadeRules.some(
        (item) =>
          item.selectorText.includes(".glass-group-item-active[data-sidebar-group-row]") &&
          item.selectorText.includes('data-sidebar-group-status="paused"'),
      ),
    ).toBe(true);
    expect(
      fadeRules.some(
        (item) =>
          item.selectorText.includes(".glass-group-item-active[data-sidebar-group-row]") &&
          item.selectorText.includes('data-sidebar-group-status="stop"'),
      ),
    ).toBe(true);
  } finally {
    style.remove();
  }
});
