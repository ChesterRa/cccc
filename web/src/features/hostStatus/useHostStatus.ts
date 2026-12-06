import { useSyncExternalStore } from "react";
import { fetchHostStatus } from "../../services/api/hostStatus";
import { parseHostReading, type HostReading } from "./hostStatusReading";

export const HOST_STATUS_INTERVAL_MS = 10_000;
/** A read still unanswered after this counts as failed, so a hung request cannot freeze it. */
const HOST_STATUS_TIMEOUT_MS = 10_000;
/** A reading older than this is shown as stale rather than current. */
export const HOST_STATUS_STALE_MS = 3 * HOST_STATUS_INTERVAL_MS;

export type HostStatusSnapshot = {
  reading: HostReading | null;
  /** When the last good reading arrived, by this browser's clock. */
  receivedAt: number | null;
  /**
   * Set once the daemon refuses the read or lacks the operation; reading stops until the
   * page loads again, so a guest or an older daemon is not asked every ten seconds.
   */
  unavailable: "denied" | "unsupported" | null;
  /** The latest read failed; the last good reading, if any, stays on screen, dimmed. */
  failed: boolean;
};

const EMPTY: HostStatusSnapshot = {
  reading: null,
  receivedAt: null,
  unavailable: null,
  failed: false,
};

let snapshot = EMPTY;
const listeners = new Set<() => void>();
let timer: number | undefined;
let inflight: AbortController | null = null;

function publish(next: HostStatusSnapshot) {
  snapshot = next;
  for (const notify of listeners) notify();
}

function clearTimer() {
  if (timer !== undefined) window.clearTimeout(timer);
  timer = undefined;
}

function visible() {
  return document.visibilityState !== "hidden";
}

/** Reads now, then once every interval while someone shows the reading and the page is visible. */
async function readThenSchedule() {
  clearTimer();
  if (!listeners.size || !visible() || snapshot.unavailable) return;
  if (!inflight) {
    const controller = new AbortController();
    inflight = controller;
    const response = await fetchHostStatus({
      signal: AbortSignal.any([controller.signal, AbortSignal.timeout(HOST_STATUS_TIMEOUT_MS)]),
    }).catch(() => null);
    if (inflight !== controller) return;
    inflight = null;
    if (response?.ok) {
      publish({
        reading: parseHostReading(response.result),
        receivedAt: Date.now(),
        unavailable: null,
        failed: false,
      });
    } else if (response && !response.ok) {
      const status = response.error.httpStatus;
      const code = response.error.code;
      if (status === 401 || status === 403 || code === "permission_denied") {
        publish({ ...EMPTY, unavailable: "denied" });
      } else if (status === 404 || code === "unknown_op" || code === "not_found") {
        publish({ ...EMPTY, unavailable: "unsupported" });
      } else {
        publish({ ...snapshot, failed: true });
      }
    } else {
      publish({ ...snapshot, failed: true });
    }
  }
  if (listeners.size && visible() && !snapshot.unavailable) {
    clearTimer();
    timer = window.setTimeout(() => void readThenSchedule(), HOST_STATUS_INTERVAL_MS);
  }
}

function onVisibilityChange() {
  if (visible()) {
    void readThenSchedule();
  } else {
    // A hidden page asks for nothing; the next showing reads at once.
    clearTimer();
    inflight?.abort();
    inflight = null;
  }
}

function subscribe(listener: () => void) {
  listeners.add(listener);
  if (listeners.size === 1) {
    document.addEventListener("visibilitychange", onVisibilityChange);
    void readThenSchedule();
  }
  return () => {
    listeners.delete(listener);
    if (listeners.size === 0) {
      document.removeEventListener("visibilitychange", onVisibilityChange);
      clearTimer();
      inflight?.abort();
      inflight = null;
    }
  };
}

const ignore = () => () => {};

/**
 * The CCCC host's memory and CPU, read only while a caller shows them. Every caller shares
 * one read; a disabled caller neither reads nor keeps the reading alive.
 */
export function useHostStatus(enabled: boolean): HostStatusSnapshot {
  return useSyncExternalStore(
    enabled ? subscribe : ignore,
    () => (enabled ? snapshot : EMPTY),
    () => EMPTY,
  );
}

/** Test seam: forget the shared reading between tests. */
export function resetHostStatusForTests() {
  clearTimer();
  inflight?.abort();
  inflight = null;
  listeners.clear();
  snapshot = EMPTY;
}
