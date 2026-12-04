import { useSyncExternalStore } from "react";

// Which messages to you make an open CCCC page play a sound. Off by default. Every page of this
// browser profile and address shares one saved level: turning it off on one page stops the others.
export type PageSoundLevel = "off" | "all" | "requests_only";

export const PAGE_SOUND_STORAGE_KEY = "cccc-page-sound";

export function normalizePageSoundLevel(value: unknown): PageSoundLevel {
  return value === "all" || value === "requests_only" ? value : "off";
}

export interface PageSoundPreference {
  level: PageSoundLevel;
  /**
   * False once reading or writing localStorage failed. The sound then counts as unsupported:
   * stopping it on every page and playing an event once both depend on that storage.
   */
  storage: boolean;
}

const SERVER_SNAPSHOT: PageSoundPreference = { level: "off", storage: true };

function load(): PageSoundPreference {
  try {
    return {
      level: normalizePageSoundLevel(window.localStorage.getItem(PAGE_SOUND_STORAGE_KEY)),
      storage: true,
    };
  } catch {
    return { level: "off", storage: false };
  }
}

const listeners = new Set<() => void>();
let snapshot: PageSoundPreference | undefined;
let detach: (() => void) | null = null;

/** The level this page last read or set, without reading storage again. */
export function pageSoundPreference(): PageSoundPreference {
  snapshot ??= load();
  return snapshot;
}

function publish(next: PageSoundPreference) {
  const current = snapshot;
  if (current && current.level === next.level && current.storage === next.storage) return;
  snapshot = next;
  for (const notify of [...listeners]) notify();
}

/** Rereads the saved level, which another page may have changed. */
export function refreshPageSoundPreference(): PageSoundPreference {
  publish(load());
  return pageSoundPreference();
}

/**
 * The saved level now. Storage events arrive later than the write that caused them, so the
 * page that plays checks this again in its lock callback and before every sound.
 */
export function currentPageSoundLevel(): PageSoundLevel {
  return refreshPageSoundPreference().level;
}

/** Applies a level on this page at once and saves it for the others. A failed save turns it off. */
export function setPageSoundLevel(level: PageSoundLevel): boolean {
  try {
    window.localStorage.setItem(PAGE_SOUND_STORAGE_KEY, level);
  } catch {
    publish({ level: "off", storage: false });
    return false;
  }
  publish({ level, storage: true });
  return true;
}

function attach() {
  const changed = (event: StorageEvent) => {
    try {
      if (event.storageArea !== window.localStorage) return;
    } catch {
      return;
    }
    // A null key means the page's storage was cleared, which turns the sound off here too.
    if (event.key === null || event.key === PAGE_SOUND_STORAGE_KEY) refreshPageSoundPreference();
  };
  const visible = () => {
    if (!document.hidden) refreshPageSoundPreference();
  };
  window.addEventListener("storage", changed);
  document.addEventListener("visibilitychange", visible);
  detach = () => {
    window.removeEventListener("storage", changed);
    document.removeEventListener("visibilitychange", visible);
  };
}

export function subscribePageSoundPreference(listener: () => void): () => void {
  listeners.add(listener);
  if (listeners.size === 1) attach();
  return () => {
    listeners.delete(listener);
    if (listeners.size === 0) {
      detach?.();
      detach = null;
    }
  };
}

export function usePageSoundPreference(): PageSoundPreference {
  return useSyncExternalStore(
    subscribePageSoundPreference,
    pageSoundPreference,
    () => SERVER_SNAPSHOT,
  );
}

/** Test seam: forget the cached snapshot so the next read loads storage again. */
export function resetPageSoundPreferenceForTests(): void {
  snapshot = undefined;
}
