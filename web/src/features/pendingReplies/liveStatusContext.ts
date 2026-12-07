import { createContext } from "react";
import type { LedgerEventStatusPayload } from "../../types";

/**
 * A previous status may be displayed while checking, but cannot authorize a send. `settled`
 * says a read covering the request has finished, whether it succeeded or failed: before that,
 * a missing status means "not read yet", not "unavailable". It is absent for a Group the
 * summary does not cover, which no read will settle.
 */
export type LivePendingStatus = {
  status: LedgerEventStatusPayload | null;
  checking: boolean;
  settled?: boolean;
};
export const LivePendingStatusContext = createContext<Record<string, LivePendingStatus> | null>(
  null,
);
