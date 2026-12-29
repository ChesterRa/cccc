import { resumeRefusalReason, resumeRefusalText } from "./resumeRefusal";
import { isAcpAuthenticationCode } from "./runtimeConfirmationKeys";

type Translate = (key: string, options?: Record<string, unknown>) => string;

/** The daemon's reason when a Group request to Chet expired before reaching Chet. */
export const CHET_WAIT_EXPIRED_REASON = "chet_wait_expired";

// Daemon-defined delivery reason codes (CCCS §6.5). Each has copy that says
// what to do next. Codes that are also daemon errors reuse that copy.
const DAEMON_ERROR_CODES = new Set(["invalid_project_root"]);
const DELIVERY_REASON_CODES = new Set([
  "missing_project_root",
  "scope_not_attached",
  "runtime_confirmation_paused",
  "resume_paused",
  "credential_rejected",
  "credential_unavailable",
  "context_window_exceeded",
  "claude_model_flag",
  "command_limit_unsupported",
  "pi_prompt_rejected",
  "agent_not_running",
  "native_receiver_unavailable",
  "daemon_restarted_unconfirmed",
  "native_receiver_unconfirmed",
]);

/**
 * Localized text for a failed or uncertain delivery. Only a recognized code
 * gets a cause; the daemon's diagnostic text is never parsed for one. An
 * uncertain delivery without one still asks to check before resending, and a
 * failed one returns an empty string: its state label already says it failed.
 */
export function deliveryReasonText(t: Translate, code: string | undefined, state: string): string {
  const key = String(code || "").trim();
  if (key === CHET_WAIT_EXPIRED_REASON) return t("chat:chetRequestNotSent");
  if (key === "kilo_terminal_options") return t("actors:kiloManagedModelHint");
  // Held until the user changes the setting back or starts a new session.
  const refusal = resumeRefusalReason(key);
  if (refusal) return resumeRefusalText(t, refusal);
  if (DAEMON_ERROR_CODES.has(key)) return t(`common:daemonErrors.${key}`, { code: key });
  // A message retry does not clear a sign-in pause; the member's Launch does.
  if (DELIVERY_REASON_CODES.has(key) || isAcpAuthenticationCode(key)) {
    return t(`chat:deliveryReasons.${key}`);
  }
  return state === "ambiguous" ? t("chat:deliveryReasons.unknownAmbiguous") : "";
}
