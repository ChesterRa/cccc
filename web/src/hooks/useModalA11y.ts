// useModalA11y: Escape key, focus trap, and body scroll lock for modals.
import { useCallback, useEffect, useId, useRef, type RefObject } from "react";

const FOCUSABLE_SELECTOR =
  'a[href], button:not([disabled]), textarea:not([disabled]), input:not([disabled]), select:not([disabled]), summary, video[controls], audio[controls], [tabindex]:not([tabindex="-1"])';

function focusableElements(modal: HTMLElement): HTMLElement[] {
  return Array.from(modal.querySelectorAll<HTMLElement>(FOCUSABLE_SELECTOR)).filter((element) => {
    if (
      element.matches(":disabled") ||
      element.hasAttribute("data-focus-guard") ||
      element.tabIndex < 0 ||
      element.closest('[hidden], [inert], [aria-hidden="true"]')
    )
      return false;
    for (let node: HTMLElement | null = element; node; node = node.parentElement) {
      const style = getComputedStyle(node);
      if (
        style.display === "none" ||
        style.visibility === "hidden" ||
        style.visibility === "collapse"
      )
        return false;
      if (
        node instanceof HTMLDetailsElement &&
        !node.open &&
        !node.querySelector(":scope > summary")?.contains(element)
      )
        return false;
    }
    return true;
  });
}

type BodyStyleSnapshot = { overflow: string; position: string; top: string; width: string };

const modalStack: string[] = [];
const modalElements = new Map<string, HTMLElement>();
let bodySnapshot: BodyStyleSnapshot | null = null;
let lockedScrollY = 0;

function isTopModal(id: string): boolean {
  return modalStack.length > 0 && modalStack[modalStack.length - 1] === id;
}

function pushModal(id: string): void {
  if (!modalStack.includes(id)) modalStack.push(id);
}

function removeModal(id: string): void {
  const idx = modalStack.indexOf(id);
  if (idx >= 0) modalStack.splice(idx, 1);
}

export function focusFirst(modal: HTMLElement): void {
  const first = focusableElements(modal)[0];
  if (first) {
    first.focus();
    return;
  }
  modal.setAttribute("tabindex", "-1");
  modal.focus();
}

function focusTopModal(previous?: HTMLElement | null): void {
  if (modalStack.length === 0) return;
  const topId = modalStack[modalStack.length - 1];
  const topModal = modalElements.get(topId);
  if (topModal && previous && topModal.contains(previous)) previous.focus();
  else if (topModal) focusFirst(topModal);
}

function lockBodyScroll(): void {
  if (typeof document === "undefined" || typeof window === "undefined") return;
  if (bodySnapshot) return;

  lockedScrollY = window.scrollY;
  bodySnapshot = {
    overflow: document.body.style.overflow,
    position: document.body.style.position,
    top: document.body.style.top,
    width: document.body.style.width,
  };

  document.body.style.overflow = "hidden";
  document.body.style.position = "fixed";
  document.body.style.top = `-${lockedScrollY}px`;
  document.body.style.width = "100%";
}

function unlockBodyScroll(): void {
  if (typeof document === "undefined" || typeof window === "undefined") return;
  if (!bodySnapshot) return;

  document.body.style.overflow = bodySnapshot.overflow;
  document.body.style.position = bodySnapshot.position;
  document.body.style.top = bodySnapshot.top;
  document.body.style.width = bodySnapshot.width;
  window.scrollTo(0, lockedScrollY);

  bodySnapshot = null;
  lockedScrollY = 0;
}

/**
 * Provides modal UX behaviors:
 * 1. Escape key closes only the top-most modal
 * 2. Focus is trapped inside the top-most modal (Tab/Shift+Tab cycle)
 * 3. Body scroll is locked while any modal is open
 */
export function useModalA11y<ElementType extends HTMLElement = HTMLDivElement>(
  isOpen: boolean,
  onClose: () => void,
  options?: {
    preserveTerminalKeys?: boolean;
    initialFocusRef?: RefObject<HTMLElement | null>;
    /**
     * Gives focus back without scrolling to it, for a dialog opened from inside the message list:
     * scrolling there would move the conversation and stop it following new messages.
     */
    preventReturnScroll?: boolean;
  },
) {
  const preserveTerminalKeys = options?.preserveTerminalKeys === true;
  const initialFocusRef = options?.initialFocusRef;
  const preventReturnScroll = options?.preventReturnScroll === true;
  const instanceId = useId();
  const modalRef = useRef<ElementType>(null);
  const previousFocusRef = useRef<HTMLElement | null>(null);
  const openedRef = useRef(false);
  const onCloseRef = useRef(onClose);

  useEffect(() => {
    onCloseRef.current = onClose;
  }, [onClose]);

  const handleEscape = useCallback(
    (e: KeyboardEvent) => {
      // Nested popovers handle Escape first in capture; do not dismiss their parent too.
      if (e.key !== "Escape" || e.defaultPrevented) return;
      if (!isTopModal(instanceId)) return;
      if (preserveTerminalKeys && e.target instanceof Element && e.target.closest(".xterm")) return;
      e.preventDefault();
      e.stopPropagation();
      onCloseRef.current();
    },
    [instanceId, preserveTerminalKeys],
  );

  const handleTab = useCallback(
    (e: KeyboardEvent) => {
      if (e.key !== "Tab") return;
      if (preserveTerminalKeys && e.target instanceof Element && e.target.closest(".xterm")) return;
      if (!isTopModal(instanceId)) return;

      const modal = modalRef.current;
      if (!modal) return;

      // A dialog layered from a portal (e.g. Radix) traps its own focus; the parent must not reclaim it.
      const active = document.activeElement;
      if (
        active instanceof Element &&
        !modal.contains(active) &&
        active.closest('[role="dialog"], [role="alertdialog"]')
      )
        return;

      // Native media controls live in the element's own shadow tree, so focus
      // stays on the element while Tab moves between them. Let the browser walk
      // them only when a trailing ModalFocusGuard can catch focus leaving the
      // player; without one, the element stays a single wrapping stop.
      const guard = modal.querySelector<HTMLElement>("[data-focus-guard]");
      if (guard && active instanceof HTMLMediaElement && modal.contains(active)) return;

      const focusables = focusableElements(modal);
      if (focusables.length === 0) {
        e.preventDefault();
        modal.setAttribute("tabindex", "-1");
        modal.focus();
        return;
      }

      const first = focusables[0];
      const last = focusables[focusables.length - 1];

      if (e.shiftKey) {
        if (active === first || !modal.contains(active)) {
          if (last instanceof HTMLMediaElement && guard) {
            // Step back from the guard natively so focus enters the player's
            // last own control instead of the element as a whole.
            guard.dataset.focusPassThrough = "true";
            guard.focus();
            return;
          }
          e.preventDefault();
          last.focus();
        }
        return;
      }

      if (active === last || !modal.contains(active)) {
        e.preventDefault();
        first.focus();
      }
    },
    [instanceId, preserveTerminalKeys],
  );

  useEffect(() => {
    if (!isOpen || typeof document === "undefined") return;

    const id = instanceId;
    // Focus goes back to where it was when the modal opened. Running again for
    // new options while open, such as another initial field, keeps that place:
    // what has focus by then may be a control the change removed.
    if (!openedRef.current) {
      openedRef.current = true;
      previousFocusRef.current =
        document.activeElement instanceof HTMLElement ? document.activeElement : null;
    }

    pushModal(id);
    lockBodyScroll();

    document.addEventListener("keydown", handleEscape);
    document.addEventListener("keydown", handleTab);

    const raf = requestAnimationFrame(() => {
      const modal = modalRef.current;
      if (!modal) return;
      modalElements.set(id, modal);
      if (isTopModal(id)) {
        const initial = initialFocusRef?.current;
        if (initial && modal.contains(initial)) initial.focus();
        else focusFirst(modal);
      }
    });

    return () => {
      cancelAnimationFrame(raf);
      document.removeEventListener("keydown", handleEscape);
      document.removeEventListener("keydown", handleTab);
      modalElements.delete(id);
      removeModal(id);

      if (modalStack.length === 0) {
        unlockBodyScroll();
        const previous = previousFocusRef.current;
        if (previous && document.contains(previous) && typeof previous.focus === "function") {
          previous.focus({ preventScroll: preventReturnScroll });
        }
      } else {
        const previous = previousFocusRef.current;
        requestAnimationFrame(() => focusTopModal(previous));
      }
    };
  }, [isOpen, instanceId, handleEscape, handleTab, initialFocusRef, preventReturnScroll]);

  useEffect(() => {
    if (!isOpen) openedRef.current = false;
  }, [isOpen]);

  return { modalRef };
}
