import type { Actor } from "../types";
type Translate = (key: string, options?: Record<string, unknown>) => string;

/** The daemon's error code when a member's saved conversation refuses a start. */
export const RESUME_REFUSED_CODE = "resume_settings_changed";

// Which change refused it: `details.reason` of the error, the delivery reason
// code, and the member's `runtime_session_refused_reason`.
const RESUME_REFUSAL_REASONS = [
  "resume_workspace",
  "resume_storage",
  "resume_address",
  "resume_settings",
  "resume_model_unconfirmed",
] as const;

export type ResumeRefusalReason = (typeof RESUME_REFUSAL_REASONS)[number];

export function resumeRefusalReason(value: unknown): ResumeRefusalReason | null {
  const reason = typeof value === "string" ? value.trim() : "";
  return (RESUME_REFUSAL_REASONS as readonly string[]).includes(reason)
    ? (reason as ResumeRefusalReason)
    : null;
}

// No space after a sentence that ends in CJK punctuation.
function joinSentences(first: string, second: string): string {
  return `${first}${/[。！？]$/.test(first) ? "" : " "}${second}`;
}

/** Whether a refused restart had already stopped the running member. */
export function previousRuntimeStopped(error: unknown): boolean {
  if (!error || typeof error !== "object") return false;
  const { details } = error as { details?: unknown };
  return (
    !!details &&
    typeof details === "object" &&
    (details as { previous_runtime_stopped?: unknown }).previous_runtime_stopped === true
  );
}

/** The next step after a refused start, and after a switch refused before it was saved. */
export type ResumeRefusalNext = "common:resumeRefused.next" | "common:resumeRefused.switchNext";

/** What changed, then how to resume the saved conversation or start over. */
export function resumeRefusalText(
  t: Translate,
  reason: ResumeRefusalReason,
  next: ResumeRefusalNext = "common:resumeRefused.next",
): string {
  return joinSentences(t(`common:resumeRefused.reasons.${reason}`), t(next));
}

/** The same text for a daemon error that carries the refusal, or null. */
export function resumeRefusalErrorText(
  t: Translate,
  error: unknown,
  next?: ResumeRefusalNext,
): string | null {
  if (!error || typeof error !== "object") return null;
  const { code, details } = error as { code?: unknown; details?: unknown };
  if (code !== RESUME_REFUSED_CODE || !details || typeof details !== "object") return null;
  const reason = resumeRefusalReason((details as { reason?: unknown }).reason);
  if (!reason) return null;
  const text = resumeRefusalText(t, reason, next);
  // Only a launch found the change, after the running member had stopped.
  return previousRuntimeStopped(error)
    ? joinSentences(t("common:resumeRefused.stopped"), text)
    : text;
}

/**
 * The saved conversation could not be reopened, and CCCC no longer retries it by itself. While
 * changed settings refuse the start, starting again is not the way on.
 */
export const resumePaused = (actor: Actor) =>
  actor.runtime_session_status === "resume_failed" &&
  !resumeRefusalReason(actor.runtime_session_refused_reason);
