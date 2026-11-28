// @vitest-environment happy-dom
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";

import {
  DEFAULT_UI_STYLE_PREFS,
  LCD_MOTION_STORAGE_KEY,
  UI_STYLE_STORAGE_KEY,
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
  delete root.dataset.lcdMotion;
});

afterEach(() => {
  vi.restoreAllMocks();
});

describe("appearance preferences", () => {
  it("accepts only known values and falls back to the defaults", () => {
    expect(normalizeUiStylePrefs({ lcdMotion: "off" })).toEqual({
      style: "preview",
      lcdMotion: "off",
    });
    // Preview is the only style: one stored by a build that offered another reads as Preview.
    expect(normalizeUiStylePrefs({ style: "lcd" }).style).toBe("preview");
    expect(normalizeUiStylePrefs({ style: "classic" }).style).toBe("preview");
    expect(normalizeUiStylePrefs({ lcdMotion: false })).toEqual(DEFAULT_UI_STYLE_PREFS);
  });

  it("restores the stored motion choice and shows Preview whatever style was stored", async () => {
    window.localStorage.setItem(UI_STYLE_STORAGE_KEY, "lcd");
    window.localStorage.setItem(LCD_MOTION_STORAGE_KEY, "off");
    const store = await loadStore();
    expect(store.getUiStylePrefs()).toEqual({ style: "preview", lcdMotion: "off" });
    store.applyUiStylePrefs(store.getUiStylePrefs());
    expect(document.documentElement.dataset.uiStyle).toBe("preview");
  });

  it("starts from the defaults when storage cannot be read", async () => {
    vi.spyOn(Storage.prototype, "getItem").mockImplementation(() => {
      throw new Error("blocked");
    });
    const store = await loadStore();
    expect(store.getUiStylePrefs()).toEqual(DEFAULT_UI_STYLE_PREFS);
  });

  it("applies, stores and announces a change once", async () => {
    const store = await loadStore();
    const listener = vi.fn();
    const root = document.documentElement;
    const unsubscribe = store.subscribeUiStylePrefs(listener);

    store.setUiStylePrefs({ lcdMotion: "off" });
    expect(root.dataset.lcdMotion).toBe("off");
    expect(window.localStorage.getItem(LCD_MOTION_STORAGE_KEY)).toBe("off");
    expect(listener).toHaveBeenCalledTimes(1);

    store.setUiStylePrefs({ lcdMotion: "off" });
    expect(listener).toHaveBeenCalledTimes(1);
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

  it("keeps a change for this page when storage cannot be written", async () => {
    const store = await loadStore();
    vi.spyOn(Storage.prototype, "setItem").mockImplementation(() => {
      throw new Error("quota");
    });
    store.setUiStylePrefs({ lcdMotion: "off" });
    expect(store.getUiStylePrefs().lcdMotion).toBe("off");
    expect(document.documentElement.dataset.lcdMotion).toBe("off");
  });
});
