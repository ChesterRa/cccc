import type { TFunction } from "i18next";
import type { GroupMeta } from "../../types";
import {
  GROUP_STATUS_LABEL_KEYS,
  getGroupRuntimeStatus,
  getGroupStatusFromSource,
} from "../../utils/groupStatus";

export interface SidebarReorderState {
  isCollapsed: boolean;
  readOnly?: boolean;
}

// The whole row is the drag activator on every viewport; there is no separate
// drag handle. Reordering is off only where the row cannot host the gesture.
export type SidebarReorderActivation = "disabled" | "row";

export function getSidebarReorderActivation({
  isCollapsed,
  readOnly,
}: SidebarReorderState): SidebarReorderActivation {
  return isCollapsed || readOnly ? "disabled" : "row";
}

export interface SidebarSensorActivationConstraints {
  mouse: { distance: number };
  touch: { delay: number; tolerance: number };
}

// Mouse and touch are separate sensors on purpose. A single pointer sensor
// receives touch input too, so a distance constraint on it would start a drag
// from the first few pixels of a scroll gesture and the list would stop
// scrolling. Touch therefore requires a long press; a mouse drag can start
// from a short distance because it never competes with scrolling.
export function getSidebarSensorActivationConstraints(): SidebarSensorActivationConstraints {
  return { mouse: { distance: 4 }, touch: { delay: 250, tolerance: 8 } };
}

export function groupSidebarScrollClass(isCollapsed: boolean): string {
  const padding = isCollapsed
    ? "px-2 pt-2 pb-[calc(0.5rem+env(safe-area-inset-bottom,0px))]"
    : "px-2 pt-2 pb-[calc(0.75rem+env(safe-area-inset-bottom,0px))]";
  return `min-h-0 flex-1 overflow-auto overscroll-contain touch-pan-y scrollbar-hide ${padding}`;
}

export function groupSidebarListClass(isCollapsed: boolean): string {
  return isCollapsed ? "flex flex-col items-center gap-2" : "space-y-0.5 md:space-y-1";
}

// Shared density for sortable and read-only rows; desktop vertical padding lives on the inner
// selection button so the 32px menu trigger does not inflate single-line rows while touch targets
// stay at least 44px.
export const groupSidebarRowClass =
  "w-full px-2 py-1.5 md:py-0 !rounded-lg transition-colors min-h-[44px] md:min-h-9 pointer-coarse:min-h-[44px] pointer-coarse:py-1.5 flex items-center gap-1.5 relative";

export const groupSidebarButtonClass =
  "flex-1 min-w-0 min-h-[44px] md:min-h-[2.125rem] md:py-1.5 pointer-coarse:min-h-[44px] pointer-coarse:py-0 flex items-center text-left";

export function formatSidebarGroupTooltip(groupTitle: string, statusLabel: string): string {
  const title = groupTitle.trim();
  const label = statusLabel.trim();
  if (!title) return label;
  if (!label) return title;
  return `${title} · ${label}`;
}

/** Quiet second-line status shown in expanded sidebar rows; stopped and offline stay single-line. */
export function sidebarGroupSubline(group: GroupMeta, t: TFunction<"layout">): string | null {
  const status = getGroupStatusFromSource(group);
  const runtime = getGroupRuntimeStatus(group);
  const runningCount =
    runtime.available === false
      ? 0
      : Math.max(0, Math.floor(Number(runtime.running_actor_count) || 0));
  const errorCount = runningCount > 0 ? Math.floor(Number(runtime.error_actor_count) || 0) : 0;
  const withErrors = (label: string) =>
    errorCount > 0 ? `${label} · ${t("sidebarStatusErrors", { count: errorCount })}` : label;
  switch (status.key) {
    case "run":
      return runningCount > 0
        ? withErrors(t("sidebarStatusRunning", { count: runningCount }))
        : t(GROUP_STATUS_LABEL_KEYS.run);
    case "idle":
      return runningCount > 0
        ? withErrors(t("sidebarStatusIdle", { count: runningCount }))
        : t(GROUP_STATUS_LABEL_KEYS.idle);
    case "paused":
      return withErrors(t(GROUP_STATUS_LABEL_KEYS.paused));
    case "unknown":
      return t(GROUP_STATUS_LABEL_KEYS.unknown);
    case "stop":
    case "offline":
      return null;
  }
}
