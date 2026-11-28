// @vitest-environment happy-dom
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";

import { DEFAULT_UI_STYLE_PREFS, UI_STYLE_STORAGE_KEY, normalizeUiStylePrefs } from "./uiStyle";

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
  it("reads any stored style as Preview, the only style", async () => {
    expect(normalizeUiStylePrefs({ style: "lcd" })).toEqual({ style: "preview" });
    expect(normalizeUiStylePrefs({ style: "classic" })).toEqual(DEFAULT_UI_STYLE_PREFS);
    window.localStorage.setItem(UI_STYLE_STORAGE_KEY, "lcd");
    const store = await loadStore();
    expect(store.getUiStylePrefs()).toEqual({ style: "preview" });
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

  it("keeps motion on whatever an earlier build stored for it", async () => {
    // The Motion switch is gone; a browser that had turned it off moves again.
    window.localStorage.setItem("cccc-ui-lcd-motion", "off");
    const store = await loadStore();
    store.applyUiStylePrefs(store.getUiStylePrefs());
    expect(document.documentElement.dataset.lcdMotion).toBe("on");
  });

  it("stills motion only while the system asks for reduced motion", async () => {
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
    reduce = true;
    notify?.();
    expect(root.dataset.lcdMotion).toBe("off");
    reduce = false;
    notify?.();
    expect(root.dataset.lcdMotion).toBe("on");
  });
});
