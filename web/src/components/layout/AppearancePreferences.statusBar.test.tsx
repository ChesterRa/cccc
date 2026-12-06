// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";
import { AppearancePreferences } from "./AppearancePreferences";
import {
  resetStatusBarPrefsForTests,
  STATUS_BAR_ITEMS_STORAGE_KEY,
} from "../../features/hostStatus/statusBarPrefs";

vi.mock("react-i18next", () => ({
  useTranslation: () => ({
    t: (key: string) => key,
    i18n: { language: "en", resolvedLanguage: "en", changeLanguage: vi.fn() },
  }),
}));

describe("status bar contents among the appearance choices", () => {
  let container: HTMLDivElement;
  let root: ReturnType<typeof createRoot>;

  async function show(statusBarChoices?: boolean) {
    await act(async () => {
      root.render(
        <AppearancePreferences
          theme="light"
          textScale={100}
          onThemeChange={() => undefined}
          onTextScaleChange={() => undefined}
          statusBarChoices={statusBarChoices}
        />,
      );
    });
  }

  beforeEach(() => {
    (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
    container = document.createElement("div");
    document.body.append(container);
    root = createRoot(container);
  });

  afterEach(async () => {
    await act(async () => root.unmount());
    container.remove();
    window.localStorage.clear();
    resetStatusBarPrefsForTests();
  });

  const keys = () =>
    Array.from(container.querySelectorAll<HTMLButtonElement>("[data-statusbar-items] > button"));

  it("is offered only to a viewer who can read the host", async () => {
    await show();
    expect(container.querySelector("[data-statusbar-items]")).toBeNull();
    await show(false);
    expect(container.querySelector("[data-statusbar-items]")).toBeNull();
  });

  it("folds behind More appearance settings with every reading shown", async () => {
    await show(true);
    const group = container.querySelector("[data-statusbar-items]");
    expect(group?.closest("[hidden]")).not.toBeNull();
    expect(keys().map((key) => [key.textContent, key.getAttribute("aria-pressed")])).toEqual([
      ["statusBarMemory", "true"],
      ["statusBarCpu", "true"],
      ["statusBarDisk", "true"],
    ]);
  });

  it("turns each reading off and on by itself and remembers it in this browser", async () => {
    await show(true);
    await act(async () => keys()[1].click());
    expect(keys().map((key) => key.getAttribute("aria-pressed"))).toEqual([
      "true",
      "false",
      "true",
    ]);
    expect(window.localStorage.getItem(STATUS_BAR_ITEMS_STORAGE_KEY)).toBe("memory,disk");
    await act(async () => keys()[0].click());
    expect(window.localStorage.getItem(STATUS_BAR_ITEMS_STORAGE_KEY)).toBe("disk");
    await act(async () => keys()[1].click());
    expect(keys().map((key) => key.getAttribute("aria-pressed"))).toEqual([
      "false",
      "true",
      "true",
    ]);
    expect(window.localStorage.getItem(STATUS_BAR_ITEMS_STORAGE_KEY)).toBe("cpu,disk");
  });
});
