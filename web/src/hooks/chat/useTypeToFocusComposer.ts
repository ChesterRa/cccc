import { useEffect, type RefObject } from "react";
import { groupMessagesVisible, useUIStore } from "../../stores/useUIStore";
import { MOBILE_VIEWPORT_MAX_WIDTH_PX } from "../../utils/responsiveLayout";

// The message log can take focus on pointer down. These buttons can retain it
// after the user returns to chat. They still own activation and navigation keys.
const CHAT_FOCUS_SOURCES = [
  '.chat-reading-scroller[role="log"]',
  "[data-message-search-trigger]",
  "[data-app-settings-trigger]",
  "[data-group-title-edit]",
  '[data-sidebar-group-row] button[aria-haspopup="menu"]',
  "[data-resource-panel-toggle]",
  "[data-workspace-files-toggle]",
  "[data-group-presentation-trigger]",
].join(", ");

const OTHER_KEYBOARD_SURFACES = [
  "dialog[open]",
  '[role="dialog"]',
  '[role="alertdialog"]',
  '[role="menu"]',
  '[role="listbox"]',
  "[data-lcd-menu]",
  "[data-workspace-file-viewer]",
].join(", ");

function isVisible(element: HTMLElement): boolean {
  return (
    !element.closest('[hidden], [inert], [aria-hidden="true"]') &&
    element.getClientRects().length > 0 &&
    getComputedStyle(element).visibility === "visible"
  );
}

export function useTypeToFocusComposer(
  groupId: string,
  composerRef: RefObject<HTMLTextAreaElement | null>,
): void {
  useEffect(() => {
    if (!groupId) return;
    const desktop = window.matchMedia(
      `(min-width: ${MOBILE_VIEWPORT_MAX_WIDTH_PX + 1}px) and (pointer: fine)`,
    );

    function handleKeyDown(event: KeyboardEvent) {
      if (
        !desktop.matches ||
        !event.isTrusted ||
        event.defaultPrevented ||
        event.isComposing ||
        event.keyCode === 229 ||
        event.altKey ||
        event.ctrlKey ||
        event.metaKey ||
        !event.key.trim() ||
        [...event.key].length !== 1
      )
        return;

      const target = event.target;
      if (!(target instanceof HTMLElement) || target !== document.activeElement) return;
      if (target !== document.body && !target.matches(CHAT_FOCUS_SOURCES)) return;
      if (target.getAttribute("aria-expanded") === "true") return;
      if (document.getSelection()?.isCollapsed === false) return;

      const composer = composerRef.current;
      if (!composer || composer.disabled || composer.readOnly || !isVisible(composer)) return;
      // A resource panel beside chat leaves it usable. The visibility check also covers
      // panels that are docked over chat or maximized.
      if (!groupMessagesVisible(groupId, useUIStore.getState())) return;
      if (
        Array.from(document.querySelectorAll<HTMLElement>(OTHER_KEYBOARD_SURFACES)).some(isVisible)
      )
        return;

      // Move focus before the browser inserts the first character at the textarea's
      // selection. Its usual input, undo and mention handling then run once.
      composer.focus({ preventScroll: true });
    }

    window.addEventListener("keydown", handleKeyDown);
    return () => window.removeEventListener("keydown", handleKeyDown);
  }, [groupId, composerRef]);
}
