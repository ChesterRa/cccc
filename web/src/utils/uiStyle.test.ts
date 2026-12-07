// @vitest-environment happy-dom
import { readFileSync } from "node:fs";
import { fileURLToPath, URL as NodeURL } from "node:url";
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";

import {
  DEFAULT_UI_STYLE_PREFS,
  LCD_BODY_STORAGE_KEY,
  LCD_MOTION_STORAGE_KEY,
  LCD_PALETTE_DARK_STORAGE_KEY,
  LCD_PALETTE_LIGHT_STORAGE_KEY,
  LCD_WIDTH_STORAGE_KEY,
  normalizeUiStylePrefs,
} from "./uiStyle";

// The store reads storage once at import, so each case loads a fresh module.
async function loadStore() {
  vi.resetModules();
  return import("./uiStyle");
}

beforeEach(() => {
  window.localStorage.clear();
  const root = document.documentElement;
  delete root.dataset.uiStyle;
  delete root.dataset.lcdBody;
  delete root.dataset.lcdWidth;
  delete root.dataset.lcdMotion;
  delete root.dataset.lcdPaletteLight;
  delete root.dataset.lcdPaletteDark;
});

afterEach(() => {
  vi.restoreAllMocks();
});

describe("LCD appearance preferences", () => {
  it("accepts only known values and falls back to the defaults", () => {
    expect(normalizeUiStylePrefs({ lcdBody: "pixel", lcdWidth: "full", lcdMotion: "off" })).toEqual(
      {
        style: "lcd",
        lcdBody: "pixel",
        lcdWidth: "full",
        lcdMotion: "off",
        lcdPaletteLight: "default",
        lcdPaletteDark: "default",
      },
    );
    expect(
      normalizeUiStylePrefs({ lcdPaletteLight: "gray", lcdPaletteDark: "blue" }),
    ).toMatchObject({ lcdPaletteLight: "gray", lcdPaletteDark: "blue" });
    // The other styles were removed: a browser that stored one returns to the pixel style.
    expect(normalizeUiStylePrefs({ style: "preview" }).style).toBe("lcd");
    expect(normalizeUiStylePrefs({ style: "classic" }).style).toBe("lcd");
    expect(normalizeUiStylePrefs({ lcdWidth: "wide" }).lcdWidth).toBe("wide");
    expect(normalizeUiStylePrefs({ lcdBody: "mono" }).lcdBody).toBe("mono");
    expect(normalizeUiStylePrefs({ lcdBody: "proportional" }).lcdBody).toBe("proportional");
    expect(
      normalizeUiStylePrefs({
        lcdBody: 1,
        lcdWidth: "max",
        lcdMotion: false,
        lcdPaletteLight: "sepia",
        lcdPaletteDark: null,
      }),
    ).toEqual(DEFAULT_UI_STYLE_PREFS);
  });

  it("restores the stored choices and ignores invalid stored values", async () => {
    window.localStorage.setItem(LCD_BODY_STORAGE_KEY, "serif");
    window.localStorage.setItem(LCD_WIDTH_STORAGE_KEY, "full");
    window.localStorage.setItem(LCD_MOTION_STORAGE_KEY, "off");
    window.localStorage.setItem(LCD_PALETTE_LIGHT_STORAGE_KEY, "blue");
    window.localStorage.setItem(LCD_PALETTE_DARK_STORAGE_KEY, "sepia");
    const store = await loadStore();
    expect(store.getUiStylePrefs()).toEqual({
      style: "lcd",
      lcdBody: "proportional",
      lcdWidth: "full",
      lcdMotion: "off",
      lcdPaletteLight: "blue",
      lcdPaletteDark: "default",
    });
  });

  it("reads the palettes before the first paint exactly as the store reads them", () => {
    const html = readFileSync(
      fileURLToPath(new NodeURL("../../index.html", import.meta.url)),
      "utf8",
    );
    const prePaint = /<script>([\s\S]*?)<\/script>/.exec(html)?.[1] ?? "";
    expect(prePaint).toContain("data-lcd-palette-");
    const root = document.documentElement;
    for (const [light, dark] of [
      ["gray", "blue"],
      ["blue", "gray"],
      ["sepia", null],
      [null, "default"],
    ] as const) {
      window.localStorage.clear();
      if (light !== null) window.localStorage.setItem(LCD_PALETTE_LIGHT_STORAGE_KEY, light);
      if (dark !== null) window.localStorage.setItem(LCD_PALETTE_DARK_STORAGE_KEY, dark);
      root.removeAttribute("data-lcd-palette-light");
      root.removeAttribute("data-lcd-palette-dark");
      new Function(prePaint)();
      const expected = normalizeUiStylePrefs({ lcdPaletteLight: light, lcdPaletteDark: dark });
      expect(root.dataset.lcdPaletteLight).toBe(expected.lcdPaletteLight);
      expect(root.dataset.lcdPaletteDark).toBe(expected.lcdPaletteDark);
    }
    root.classList.remove("light", "dark");
  });

  it("defaults to proportional while preserving saved monospace and pixel choices", async () => {
    let store = await loadStore();
    expect(store.getUiStylePrefs().lcdBody).toBe("proportional");
    window.localStorage.setItem(LCD_BODY_STORAGE_KEY, "mono");
    store = await loadStore();
    expect(store.getUiStylePrefs().lcdBody).toBe("mono");
    window.localStorage.setItem(LCD_BODY_STORAGE_KEY, "pixel");
    store = await loadStore();
    expect(store.getUiStylePrefs().lcdBody).toBe("pixel");
  });

  it("starts from the defaults when storage cannot be read", async () => {
    vi.spyOn(Storage.prototype, "getItem").mockImplementation(() => {
      throw new Error("blocked");
    });
    const store = await loadStore();
    expect(store.getUiStylePrefs()).toEqual(DEFAULT_UI_STYLE_PREFS);
  });

  it("applies, stores and announces a change", async () => {
    const store = await loadStore();
    const listener = vi.fn();
    const root = document.documentElement;
    const unsubscribe = store.subscribeUiStylePrefs(listener);

    store.setUiStylePrefs({ lcdBody: "pixel" });
    expect(root.dataset.lcdBody).toBe("pixel");
    expect(root.dataset.lcdWidth).toBe("column");
    expect(window.localStorage.getItem(LCD_BODY_STORAGE_KEY)).toBe("pixel");
    expect(listener).toHaveBeenCalledTimes(1);

    store.setUiStylePrefs({ lcdBody: "pixel" });
    expect(listener).toHaveBeenCalledTimes(1);

    store.setUiStylePrefs({ lcdWidth: "full" });
    expect(root.dataset.lcdWidth).toBe("full");
    expect(window.localStorage.getItem(LCD_WIDTH_STORAGE_KEY)).toBe("full");
    expect(listener).toHaveBeenCalledTimes(2);

    store.setUiStylePrefs({ lcdPaletteDark: "gray" });
    expect(root.dataset.lcdPaletteDark).toBe("gray");
    expect(root.dataset.lcdPaletteLight).toBe("default");
    expect(window.localStorage.getItem(LCD_PALETTE_DARK_STORAGE_KEY)).toBe("gray");
    expect(window.localStorage.getItem(LCD_PALETTE_LIGHT_STORAGE_KEY)).toBeNull();
    expect(listener).toHaveBeenCalledTimes(3);
    unsubscribe();
  });

  it("marks motion off for the user's choice or the system's reduced-motion setting", async () => {
    let reduce = false;
    let notify: (() => void) | undefined;
    vi.spyOn(window, "matchMedia").mockImplementation(
      (query: string) =>
        ({
          media: query,
          get matches() {
            return reduce;
          },
          addEventListener: (_type: string, listener: () => void) => {
            notify = listener;
          },
          removeEventListener: () => {},
        }) as unknown as MediaQueryList,
    );
    const store = await loadStore();
    const root = document.documentElement;

    store.applyUiStylePrefs(store.getUiStylePrefs());
    expect(root.dataset.lcdMotion).toBe("on");
    store.setUiStylePrefs({ lcdMotion: "off" });
    expect(root.dataset.lcdMotion).toBe("off");
    expect(window.localStorage.getItem(LCD_MOTION_STORAGE_KEY)).toBe("off");
    store.setUiStylePrefs({ lcdMotion: "on" });
    expect(root.dataset.lcdMotion).toBe("on");

    reduce = true;
    notify?.();
    expect(root.dataset.lcdMotion).toBe("off");
    expect(store.getUiStylePrefs().lcdMotion).toBe("on");
  });

  it("stores only the changed choice, keeping what another tab stored for the rest", async () => {
    const store = await loadStore();
    window.localStorage.setItem(LCD_WIDTH_STORAGE_KEY, "full");
    store.setUiStylePrefs({ lcdBody: "pixel" });
    expect(window.localStorage.getItem(LCD_BODY_STORAGE_KEY)).toBe("pixel");
    expect(window.localStorage.getItem(LCD_WIDTH_STORAGE_KEY)).toBe("full");
  });

  it("keeps a change for this page when storage cannot be written", async () => {
    const store = await loadStore();
    vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => {
      throw new Error("quota");
    });
    store.setUiStylePrefs({ lcdBody: "pixel" });
    expect(store.getUiStylePrefs().lcdBody).toBe("pixel");
    expect(document.documentElement.dataset.lcdBody).toBe("pixel");
  });
});
