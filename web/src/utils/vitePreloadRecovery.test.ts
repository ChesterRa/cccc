// @vitest-environment happy-dom
import { describe, expect, it, vi } from "vite-plus/test";

import {
  claimVitePreloadReload,
  isDynamicImportError,
  markFailedPreloads,
  recoverDynamicImportError,
  refetchFailedPreloads,
} from "./vitePreloadRecovery";

function memoryStorage(): Storage {
  const values = new Map<string, string>();
  return {
    get length() {
      return values.size;
    },
    clear: () => values.clear(),
    getItem: (key) => values.get(key) ?? null,
    key: (index) => [...values.keys()][index] ?? null,
    removeItem: (key) => values.delete(key),
    setItem: (key, value) => values.set(key, value),
  };
}

describe("claimVitePreloadReload", () => {
  it("allows one reload per cooldown window", () => {
    const storage = memoryStorage();

    expect(claimVitePreloadReload(storage, 1_000)).toBe(true);
    expect(claimVitePreloadReload(storage, 2_000)).toBe(false);
    expect(claimVitePreloadReload(storage, 16_000)).toBe(true);
  });

  it("does not reload when session storage cannot persist the cooldown", () => {
    const storage = {
      getItem: () => {
        throw new Error("storage disabled");
      },
    } as unknown as Storage;

    expect(claimVitePreloadReload(storage, 1_000)).toBe(false);
  });

  it("does not reload when the cooldown marker cannot be written", () => {
    const storage = {
      getItem: () => null,
      setItem: () => {
        throw new Error("storage disabled");
      },
    } as unknown as Storage;

    expect(claimVitePreloadReload(storage, 1_000)).toBe(false);
  });
});

describe("isDynamicImportError", () => {
  it.each([
    "Failed to fetch dynamically imported module: http://localhost:5555/ui/chunk.js",
    "error loading dynamically imported module: /ui/chunk.js",
    "Unable to preload CSS for /ui/assets/AppModals.css",
    "Importing a module script failed.",
  ])("recognizes a browser module-load failure: %s", (message) => {
    expect(isDynamicImportError(new TypeError(message))).toBe(true);
  });

  it("ignores unrelated runtime errors", () => {
    expect(isDynamicImportError(new TypeError("Cannot read properties of undefined"))).toBe(false);
  });
});

describe("recoverDynamicImportError", () => {
  it("hands a stale dynamic import to the reload, which decides when to reload", () => {
    const reload = vi.fn();
    const error = new TypeError("Failed to fetch dynamically imported module: /ui/chunk.js");

    expect(recoverDynamicImportError(error, reload)).toBe(true);
    expect(reload).toHaveBeenCalledTimes(1);
  });

  it("leaves unrelated component errors untouched", () => {
    const reload = vi.fn();

    expect(
      recoverDynamicImportError(new TypeError("Cannot read properties of undefined"), reload),
    ).toBe(false);
    expect(reload).not.toHaveBeenCalled();
  });
});

it("fetches again only the scripts whose preload failed, and not for longer than allowed", async () => {
  const link = (rel: string, name: string) => {
    const element = document.head.appendChild(document.createElement("link"));
    element.rel = rel;
    element.href = `http://localhost/ui/${name}`;
    return element;
  };
  markFailedPreloads();
  link("modulepreload", "loaded.js");
  link("modulepreload", "a.js").dispatchEvent(new Event("error"));
  link("modulepreload", "b.js").dispatchEvent(new Event("error"));
  // Any other file is asked for again anyway.
  link("icon", "c.png").dispatchEvent(new Event("error"));
  const asked: string[] = [];
  const get = vi.spyOn(globalThis, "fetch").mockImplementation((url, init) => {
    asked.push(String(url).split("/").at(-1)!);
    if (String(url).endsWith("a.js")) return Promise.reject(new TypeError("cut"));
    // No answer ever comes, until the time is up.
    return new Promise((_, reject) => {
      init?.signal?.addEventListener("abort", () => reject(new Error("too long")));
    });
  });
  await refetchFailedPreloads(20);
  expect(asked).toEqual(["a.js", "b.js"]);
  get.mockRestore();
});
