import type { ChetStatus } from "../../services/api/chet";

/**
 * Where Chet's session stands, from the two facts the host reports: whether the user stopped
 * Chet, and the session it can confirm. A busy owner proves nothing either way, so it is read
 * first; a stop counts as finished only when no session is left.
 */
export type ChetLifecycle =
  /** No usable status yet, or it could not be read. */
  | "unknown"
  /** Stopped by the user while the owner is busy: whether the session ended is not known. */
  | "paused_busy"
  /** The owner is busy; Chet may be starting, working or stopping. */
  | "busy"
  /** Stopped by the user, but the session has not ended yet; stopping again may finish it. */
  | "stop_pending"
  | "stopped"
  | "running"
  /** No session and no stop: the next request starts Chet. */
  | "not_started";

export function chetLifecycle(status: ChetStatus | null): ChetLifecycle {
  if (!status) return "unknown";
  if (status.owner_busy) return status.manually_stopped ? "paused_busy" : "busy";
  if (status.manually_stopped) return status.generation ? "stop_pending" : "stopped";
  return status.generation ? "running" : "not_started";
}

/**
 * How Chet's head reads while it takes no new requests: "stopped" only once its session has
 * ended, "paused" while that is not confirmed; null when Chet takes requests.
 */
export function chetPause(lifecycle: ChetLifecycle): "stopped" | "paused" | null {
  if (lifecycle === "stopped") return "stopped";
  return lifecycle === "stop_pending" || lifecycle === "paused_busy" ? "paused" : null;
}

/**
 * Why Chet's head is dimmed, as a member's is when it is not running: a stop, as in
 * `chetPause`, or a Chet that has not started. Only a stop turns requests away; a Chet that
 * has not started still starts when it is given work.
 */
export type ChetDim = "stopped" | "paused" | "not_started";

export function chetDim(lifecycle: ChetLifecycle): ChetDim | null {
  return chetPause(lifecycle) ?? (lifecycle === "not_started" ? "not_started" : null);
}

/** The dimmed head's word for its tooltip, as a namespaced key. */
export function chetDimTipKey(dim: ChetDim): string {
  if (dim === "stopped") return "actors:stopped";
  return dim === "paused" ? "modals:chet.lifecycle.paused" : "modals:chet.lifecycle.notStarted";
}

/** The line that explains a stop, as a modals key; none while Chet takes requests. */
export function chetLifecycleNoteKey(lifecycle: ChetLifecycle): string {
  if (lifecycle === "stopped") return "chet.lifecycle.stoppedNote";
  if (lifecycle === "stop_pending") return "chet.lifecycle.stopPendingNote";
  if (lifecycle === "paused_busy") return "chet.lifecycle.pausedBusyNote";
  return "";
}

/**
 * A busy owner or an unreadable status says nothing new about the session: the keys stay as the
 * last status left them, but cannot be used, so they neither flicker nor report a stop.
 */
export function chetLifecycleHeld(lifecycle: ChetLifecycle): boolean {
  return lifecycle === "busy" || lifecycle === "paused_busy" || lifecycle === "unknown";
}
