import { useSyncExternalStore } from "react";

// The most terminals one page of the terminal view may show. This browser remembers the
// choice for every Group. A work area too small for the choice shows fewer panes; it never
// shows more.
export type TerminalPaneLimit = 1 | 2 | 4;

export const TERMINAL_PANE_LIMIT_STORAGE_KEY = "cccc-terminal-pane-limit";
export const DEFAULT_TERMINAL_PANE_LIMIT: TerminalPaneLimit = 4;
export const TERMINAL_PANE_LIMITS: readonly TerminalPaneLimit[] = [4, 2, 1];

export function normalizeTerminalPaneLimit(value: unknown): TerminalPaneLimit {
  const limit = typeof value === "string" ? Number(value) : value;
  return limit === 1 || limit === 2 ? limit : DEFAULT_TERMINAL_PANE_LIMIT;
}

function loadTerminalPaneLimit(): TerminalPaneLimit {
  try {
    if (typeof localStorage === "undefined") return DEFAULT_TERMINAL_PANE_LIMIT;
    return normalizeTerminalPaneLimit(localStorage.getItem(TERMINAL_PANE_LIMIT_STORAGE_KEY));
  } catch (error) {
    console.warn("Failed to read the terminal layout from localStorage:", error);
    return DEFAULT_TERMINAL_PANE_LIMIT;
  }
}

function saveTerminalPaneLimit(limit: TerminalPaneLimit): void {
  try {
    if (typeof localStorage === "undefined") return;
    localStorage.setItem(TERMINAL_PANE_LIMIT_STORAGE_KEY, String(limit));
  } catch (error) {
    console.warn("Failed to persist the terminal layout to localStorage:", error);
  }
}

// One page holds one value, as with the composer send key: localStorage only tells a new
// page the saved choice, and other tabs keep theirs until their user changes it there.
const limitListeners = new Set<() => void>();
let pageLimit: TerminalPaneLimit | undefined;

function readTerminalPaneLimit(): TerminalPaneLimit {
  pageLimit ??= loadTerminalPaneLimit();
  return pageLimit;
}

function subscribeTerminalPaneLimit(listener: () => void): () => void {
  limitListeners.add(listener);
  return () => {
    limitListeners.delete(listener);
  };
}

/** Changes this page's limit at once, then persists it; a failed save still applies here. */
export function setTerminalPaneLimit(next: TerminalPaneLimit): void {
  pageLimit = next;
  saveTerminalPaneLimit(next);
  for (const notify of limitListeners) notify();
}

export function useTerminalPaneLimit(): TerminalPaneLimit {
  return useSyncExternalStore(
    subscribeTerminalPaneLimit,
    readTerminalPaneLimit,
    () => DEFAULT_TERMINAL_PANE_LIMIT,
  );
}
