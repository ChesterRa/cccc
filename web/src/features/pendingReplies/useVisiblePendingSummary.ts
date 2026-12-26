import { useContext } from "react";
import { useUIStore } from "../../stores/useUIStore";
import { PendingSummaryContext } from "./context";
import { aggregatePendingIndicator } from "./indicator";

/** The pending-reply summary where its indicators are shown; null where they are turned off. */
export function useVisiblePendingSummary() {
  const summary = useContext(PendingSummaryContext);
  const shown = useUIStore((state) => state.showPendingPrompts);
  return shown ? summary : null;
}

/** Same instance-wide count on the phone's menu and on surfaces that cover it. */
export function usePendingTotal() {
  const pending = useVisiblePendingSummary();
  return pending
    ? aggregatePendingIndicator(pending.summaries, Object.keys(pending.summaries))
    : null;
}
