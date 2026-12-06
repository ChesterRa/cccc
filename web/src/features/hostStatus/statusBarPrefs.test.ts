// @vitest-environment happy-dom
import { afterEach, describe, expect, it } from "vite-plus/test";
import {
  normalizeStatusBarItems,
  readStoredStatusBarPrefs,
  resetStatusBarPrefsForTests,
  setStatusBarItem,
  STATUS_BAR_ITEMS_STORAGE_KEY,
} from "./statusBarPrefs";

describe("status bar preferences", () => {
  afterEach(() => {
    window.localStorage.clear();
    resetStatusBarPrefsForTests();
  });

  it("shows every reading until the person chooses, then keeps the reading order", () => {
    expect(normalizeStatusBarItems(null)).toEqual(["memory", "cpu", "disk"]);
    expect(normalizeStatusBarItems("disk,cpu,memory")).toEqual(["memory", "cpu", "disk"]);
    expect(normalizeStatusBarItems("cpu")).toEqual(["cpu"]);
    expect(normalizeStatusBarItems("")).toEqual([]);
    expect(normalizeStatusBarItems("gpu, disk")).toEqual(["disk"]);
  });

  it("stores one item's change and leaves the others as they were", () => {
    setStatusBarItem("cpu", false);
    expect(window.localStorage.getItem(STATUS_BAR_ITEMS_STORAGE_KEY)).toBe("memory,disk");
    setStatusBarItem("memory", false);
    setStatusBarItem("disk", false);
    expect(window.localStorage.getItem(STATUS_BAR_ITEMS_STORAGE_KEY)).toBe("");
    resetStatusBarPrefsForTests();
    expect(readStoredStatusBarPrefs().items).toEqual([]);
    setStatusBarItem("disk", true);
    expect(window.localStorage.getItem(STATUS_BAR_ITEMS_STORAGE_KEY)).toBe("disk");
  });
});
