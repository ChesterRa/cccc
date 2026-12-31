import type { KeyboardEvent } from "react";

type Keys = Pick<
  KeyboardEvent,
  "key" | "ctrlKey" | "metaKey" | "altKey" | "shiftKey" | "keyCode"
> & { nativeEvent: { isComposing?: boolean } };

/** Ctrl+Enter, or Command+Enter on a Mac. Never the Enter that ends an IME composition. */
export function isSaveShortcut(event: Keys): boolean {
  if (event.nativeEvent.isComposing || event.keyCode === 229) return false;
  if (event.key !== "Enter" || event.altKey || event.shiftKey) return false;
  return event.ctrlKey || event.metaKey;
}

/**
 * For a form's capture phase: the shortcut presses the form's own Save key, so it saves
 * exactly when that key would, and a field's own Enter handling does not also run.
 * An open list or a popup opened from the form keeps the keys it was given.
 */
export function pressOnSaveShortcut(saveKey: string) {
  return (event: KeyboardEvent<HTMLElement>) => {
    if (!isSaveShortcut(event)) return;
    const target = event.target as HTMLElement;
    if (!event.currentTarget.contains(target) || target.closest('[aria-expanded="true"]')) return;
    event.preventDefault();
    event.stopPropagation();
    if (event.repeat) return;
    const key = event.currentTarget.querySelector<HTMLButtonElement>(saveKey);
    if (key && !key.disabled) key.click();
  };
}
