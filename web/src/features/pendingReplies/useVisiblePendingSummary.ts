import { useContext } from "react";
import { useGroupStore } from "../../stores/useGroupStore";
import { useUIStore } from "../../stores/useUIStore";
import { PendingSummaryContext } from "./context";
import { aggregatePendingIndicator } from "./indicator";

/** The pending-reply summary where its indicators are shown; null where they are turned off. */
export function useVisiblePendingSummary() {
  const summary = useContext(PendingSummaryContext);
  const shown = useUIStore((state) => state.showPendingPrompts);
  return shown ? summary : null;
}

/** Something new in a Group: its newest message to the user has not been seen. */
export function useGroupNews(groupId: string): boolean {
  const summary = useVisiblePendingSummary()?.summaries[groupId];
  const archived = useGroupStore((state) => state.archivedGroupIds.includes(groupId));
  return !!summary?.newMessageId && !archived;
}

/** Something new in any Group, for the phone's menu. Another view may cover the open one. */
export function useAnyGroupNews(): boolean {
  const summaries = useVisiblePendingSummary()?.summaries;
  const archived = useGroupStore((state) => state.archivedGroupIds);
  return Object.entries(summaries ?? {}).some(
    ([id, summary]) => !!summary.newMessageId && !archived.includes(id),
  );
}

/** Same instance-wide count on the phone's menu and on surfaces that cover it. */
export function usePendingTotal() {
  const pending = useVisiblePendingSummary();
  return pending
    ? aggregatePendingIndicator(pending.summaries, Object.keys(pending.summaries))
    : null;
}
