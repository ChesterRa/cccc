import { useSyncExternalStore } from "react";

export type StatusBarItem = "memory" | "cpu" | "disk";
export const STATUS_BAR_ITEMS: readonly StatusBarItem[] = ["memory", "cpu", "disk"];

export type StatusBarPrefs = {
  /** Shown items, always in the fixed reading order. Empty hides the readings. */
  items: readonly StatusBarItem[];
};

export const STATUS_BAR_ITEMS_STORAGE_KEY = "cccc-ui-statusbar-items";

const DEFAULT_PREFS: StatusBarPrefs = { items: STATUS_BAR_ITEMS };

function readStorage(key: string): string | null {
  try {
    return window.localStorage.getItem(key);
  } catch {
    return null;
  }
}

function writeStorage(key: string, value: string) {
  try {
    window.localStorage.setItem(key, value);
  } catch {
    // Blocked storage keeps the choice for this page only.
  }
}

/** A stored list keeps the known items it names, in reading order; anything else is the default. */
export function normalizeStatusBarItems(value: string | null): readonly StatusBarItem[] {
  if (value === null) return STATUS_BAR_ITEMS;
  const named = new Set(value.split(",").map((part) => part.trim()));
  return STATUS_BAR_ITEMS.filter((item) => named.has(item));
}

export function readStoredStatusBarPrefs(): StatusBarPrefs {
  if (typeof window === "undefined") return DEFAULT_PREFS;
  return { items: normalizeStatusBarItems(readStorage(STATUS_BAR_ITEMS_STORAGE_KEY)) };
}

let current: StatusBarPrefs | null = null;
const listeners = new Set<() => void>();

function getPrefs(): StatusBarPrefs {
  current ??= readStoredStatusBarPrefs();
  return current;
}

/** Shows or hides one item; the others keep their state and the reading order stays fixed. */
export function setStatusBarItem(item: StatusBarItem, shown: boolean) {
  const prefs = getPrefs();
  const next = STATUS_BAR_ITEMS.filter((name) =>
    name === item ? shown : prefs.items.includes(name),
  );
  if (next.length === prefs.items.length && next.every((name, i) => name === prefs.items[i]))
    return;
  current = { ...prefs, items: next };
  writeStorage(STATUS_BAR_ITEMS_STORAGE_KEY, next.join(","));
  listeners.forEach((listener) => listener());
}

function subscribe(listener: () => void) {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

export function useStatusBarPrefs(): StatusBarPrefs {
  return useSyncExternalStore(subscribe, getPrefs, () => DEFAULT_PREFS);
}

/** Test seam: read storage again on next use. */
export function resetStatusBarPrefsForTests() {
  current = null;
  listeners.clear();
}
