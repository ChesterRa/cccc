import { useSyncExternalStore } from "react";

// Which keystroke sends the composer's message. This browser remembers the choice.
export type ComposerSendKey = "mod_enter" | "enter";

export const COMPOSER_SEND_KEY_STORAGE_KEY = "cccc-composer-send-key";
export const DEFAULT_COMPOSER_SEND_KEY: ComposerSendKey = "mod_enter";

export function normalizeComposerSendKey(value: unknown): ComposerSendKey {
  return value === "enter" ? "enter" : DEFAULT_COMPOSER_SEND_KEY;
}

function loadComposerSendKeyPreference(): ComposerSendKey {
  try {
    if (typeof localStorage === "undefined") return DEFAULT_COMPOSER_SEND_KEY;
    return normalizeComposerSendKey(localStorage.getItem(COMPOSER_SEND_KEY_STORAGE_KEY));
  } catch (error) {
    console.warn("Failed to read composer send key from localStorage:", error);
    return DEFAULT_COMPOSER_SEND_KEY;
  }
}

function saveComposerSendKeyPreference(sendKey: ComposerSendKey): void {
  try {
    if (typeof localStorage === "undefined") return;
    localStorage.setItem(COMPOSER_SEND_KEY_STORAGE_KEY, sendKey);
  } catch (error) {
    console.warn("Failed to persist composer send key to localStorage:", error);
  }
}

// One page holds exactly one value: rendering and key handling in every composer read it,
// and writes go through setComposerSendKey. localStorage is only how a new page learns the
// saved choice — storage events are deliberately not followed, so each page keeps its own
// value until its user changes it there.
const sendKeyListeners = new Set<() => void>();
let pageSendKey: ComposerSendKey | undefined;

function readComposerSendKey(): ComposerSendKey {
  pageSendKey ??= loadComposerSendKeyPreference();
  return pageSendKey;
}

function subscribeComposerSendKey(listener: () => void): () => void {
  sendKeyListeners.add(listener);
  return () => {
    sendKeyListeners.delete(listener);
  };
}

/** Changes this page's send key at once, then persists it; a failed save still applies here. */
export function setComposerSendKey(next: ComposerSendKey): void {
  pageSendKey = next;
  saveComposerSendKeyPreference(next);
  for (const notify of sendKeyListeners) notify();
}

/** The page's one send-key value; every subscriber re-renders when it changes. */
export function useComposerSendKey(): ComposerSendKey {
  // Static markup has no subscription; server renders settle on the default key.
  return useSyncExternalStore(
    subscribeComposerSendKey,
    readComposerSendKey,
    () => DEFAULT_COMPOSER_SEND_KEY,
  );
}

type EnterKeystroke = Pick<KeyboardEvent, "key" | "shiftKey" | "altKey" | "ctrlKey" | "metaKey">;

/**
 * Ctrl/Cmd+Enter always sends. With the Enter preference a bare Enter sends too,
 * and Shift+Enter (or Alt+Enter) still starts a new line. Input-method composition
 * is the caller's to exclude before asking.
 */
export function isComposerSendKeystroke(sendKey: ComposerSendKey, event: EnterKeystroke): boolean {
  if (event.key !== "Enter") return false;
  if (event.ctrlKey || event.metaKey) return true;
  return sendKey === "enter" && !event.shiftKey && !event.altKey;
}
