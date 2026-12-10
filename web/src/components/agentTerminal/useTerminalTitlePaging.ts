import { useRef, type PointerEvent } from "react";
import { shouldHandleSwipeNavigation } from "../../hooks/useSwipeNavigation";

export type TerminalPageAction = (direction: -1 | 1) => void;

// A grid pane's compact title bar. With page keys (phones), a pane narrower than 480 px gives
// the identity its own row and the page keys and controls the next, so agent and Group
// terminal panes keep one header shape while the user pages between them.
export function compactTitleBarClass(paged: boolean): string {
  return `flex min-h-9 shrink-0 items-center border-b border-[var(--glass-border-subtle)] px-2 text-xs group-focus-within/runtime-pane:bg-[var(--glass-tab-bg-active)] [@media(pointer:coarse)]:min-h-11 ${
    paged
      ? // Wrapped onto two rows, the keys sit on the bottom edge: touch screens keep 6px below
        // them so their touch pad stays inside the bar instead of under the terminal.
        "flex-wrap gap-y-1 @min-[480px]/actor-view:flex-nowrap @min-[480px]/actor-view:gap-2 pointer-coarse:pb-1.5 pointer-coarse:@min-[480px]/actor-view:pb-0"
      : "gap-2"
  }`;
}

export function compactIdentityClass(paged: boolean): string {
  return paged
    ? "flex min-w-0 flex-1 items-center gap-2 basis-full min-h-8 @min-[480px]/actor-view:basis-auto"
    : "flex min-w-0 flex-1 items-center gap-2";
}

// Bind to the grid pane's title bar. The terminal owns gestures in its body.
export function useTerminalTitlePaging(onPage?: TerminalPageAction) {
  const start = useRef<{ id: number; x: number; y: number } | null>(null);
  const clear = () => {
    start.current = null;
  };
  return {
    onPointerDown(event: PointerEvent<HTMLDivElement>) {
      clear();
      if (
        !onPage ||
        event.pointerType !== "touch" ||
        !event.isPrimary ||
        !shouldHandleSwipeNavigation(event.target, event.currentTarget)
      )
        return;
      start.current = { id: event.pointerId, x: event.clientX, y: event.clientY };
    },
    onPointerMove(event: PointerEvent<HTMLDivElement>) {
      if (start.current?.id !== event.pointerId) return;
      // A vertical gesture belongs to scrolling, even if it later turns sideways.
      if (Math.abs(event.clientY - start.current.y) > 16) clear();
    },
    onPointerUp(event: PointerEvent<HTMLDivElement>) {
      const origin = start.current;
      clear();
      if (
        !origin ||
        origin.id !== event.pointerId ||
        !onPage ||
        window.getSelection()?.isCollapsed === false
      )
        return;
      const dx = event.clientX - origin.x,
        dy = event.clientY - origin.y;
      if (Math.abs(dx) < 60 || Math.abs(dx) <= Math.abs(dy) * 2) return;
      event.stopPropagation();
      onPage(dx < 0 ? 1 : -1);
    },
    onPointerCancel: clear,
    onLostPointerCapture: clear,
  };
}
