// @vitest-environment happy-dom
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";
import {
  PAGE_SOUND_STORAGE_KEY,
  currentPageSoundLevel,
  pageSoundPreference,
  resetPageSoundPreferenceForTests,
  setPageSoundLevel,
  subscribePageSoundPreference,
} from "./pageSound";

beforeEach(() => {
  localStorage.clear();
  resetPageSoundPreferenceForTests();
});

afterEach(() => {
  vi.restoreAllMocks();
});

function fromAnotherPage(value: string | null) {
  if (value === null) localStorage.clear();
  else localStorage.setItem(PAGE_SOUND_STORAGE_KEY, value);
  window.dispatchEvent(
    new StorageEvent("storage", {
      key: value === null ? null : PAGE_SOUND_STORAGE_KEY,
      storageArea: localStorage,
    }),
  );
}

it("is off by default and reads only the known saved levels", () => {
  expect(pageSoundPreference()).toEqual({ level: "off", storage: true });
  localStorage.setItem(PAGE_SOUND_STORAGE_KEY, "requests_only");
  resetPageSoundPreferenceForTests();
  expect(pageSoundPreference().level).toBe("requests_only");
  localStorage.setItem(PAGE_SOUND_STORAGE_KEY, "loud");
  resetPageSoundPreferenceForTests();
  expect(pageSoundPreference().level).toBe("off");
});

it("applies a change on this page at once and saves it for the others", () => {
  const seen = vi.fn();
  const stop = subscribePageSoundPreference(seen);
  expect(setPageSoundLevel("all")).toBe(true);
  expect(localStorage.getItem(PAGE_SOUND_STORAGE_KEY)).toBe("all");
  expect(pageSoundPreference()).toEqual({ level: "all", storage: true });
  expect(seen).toHaveBeenCalledTimes(1);
  // The same level again is no change.
  setPageSoundLevel("all");
  expect(seen).toHaveBeenCalledTimes(1);
  stop();
});

it("follows another page's change, and a cleared storage turns it off", () => {
  const seen = vi.fn();
  const stop = subscribePageSoundPreference(seen);
  setPageSoundLevel("all");
  fromAnotherPage("requests_only");
  expect(pageSoundPreference().level).toBe("requests_only");
  fromAnotherPage(null);
  expect(pageSoundPreference().level).toBe("off");
  expect(seen).toHaveBeenCalledTimes(3);
  // Another key is not ours.
  localStorage.setItem(PAGE_SOUND_STORAGE_KEY, "all");
  window.dispatchEvent(new StorageEvent("storage", { key: "other", storageArea: localStorage }));
  expect(pageSoundPreference().level).toBe("off");
  stop();
});

it("rereads storage on request, because storage events arrive later than the write", () => {
  setPageSoundLevel("all");
  localStorage.setItem(PAGE_SOUND_STORAGE_KEY, "off");
  expect(pageSoundPreference().level).toBe("all");
  expect(currentPageSoundLevel()).toBe("off");
  expect(pageSoundPreference().level).toBe("off");
});

it("counts a storage that cannot be read or written as unsupported", () => {
  vi.spyOn(localStorage, "getItem").mockImplementation(() => {
    throw new Error("blocked");
  });
  expect(pageSoundPreference()).toEqual({ level: "off", storage: false });
  vi.restoreAllMocks();
  resetPageSoundPreferenceForTests();

  vi.spyOn(localStorage, "setItem").mockImplementation(() => {
    throw new Error("full");
  });
  expect(setPageSoundLevel("all")).toBe(false);
  expect(pageSoundPreference()).toEqual({ level: "off", storage: false });
});
