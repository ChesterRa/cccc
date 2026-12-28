import type { CodexVoiceReadiness } from "../../services/api";
import { RUNTIME_INFO } from "../../types";
import { isAcpAuthenticationCode } from "../../utils/runtimeConfirmationKeys";
import type { CodexVoiceSessionController } from "./useCodexVoiceSessionController";
import { microphoneNeedsSecureContext } from "./codexVoiceMedia";
import { formatCodexVoiceName } from "./codexVoicePreferences";
import { chetHermesProblemText, chetStartFailureText } from "../chet/chetStartProblemText";
import { isHermesStartProblemCode } from "../../services/api/chet";

/** Active-call metadata takes precedence over the next-call selection. */
export function codexVoiceDisplayIdentity(
  controller: Pick<CodexVoiceSessionController, "call" | "preferences">,
) {
  const selection = controller.call || controller.preferences;
  return { provider: selection.provider || "codex", voice: formatCodexVoiceName(selection.voice) };
}

/**
 * The call label reflects voice service readiness. Chet checks its runtime when a request
 * is handed to it.
 */
export function codexVoiceCallStatus(
  controller: Pick<
    CodexVoiceSessionController,
    | "externalCall"
    | "checking"
    | "isEngaged"
    | "readiness"
    | "phase"
    | "error"
    | "refreshError"
    | "microphoneMuted"
  >,
) {
  // A call needs only the voice connection, whoever it starts with: Chet's runtime starts when
  // the call first hands Chet a request, and a problem there fails only that request.
  const blocked =
    !controller.isEngaged &&
    Boolean(
      controller.readiness &&
      (Boolean(controller.readiness.realtime_unavailable_reason) ||
        !controller.readiness.realtime_credentials_available ||
        controller.readiness.realtime_runtime_available === false),
    );
  const labelKey = controller.externalCall
    ? "codexVoiceActiveElsewhere"
    : !controller.isEngaged && controller.checking
      ? "codexVoiceChecking"
      : blocked
        ? "codexVoiceCallBlocked"
        : !controller.isEngaged && controller.error
          ? "codexVoicePhase.failed"
          : !controller.isEngaged && controller.refreshError
            ? controller.readiness
              ? "codexVoiceStatusStaleLabel"
              : "codexVoiceStatusUnavailableLabel"
            : !controller.isEngaged && !controller.readiness && controller.phase === "idle"
              ? "codexVoiceChecking"
              : // Muted, the call is not listening, though the voice may still speak.
                controller.phase === "listening" && controller.microphoneMuted
                ? "codexVoiceMicrophoneMuted"
                : `codexVoicePhase.${controller.phase}`;
  return { blocked, labelKey };
}

export function codexVoiceAnalystReadinessProblem(
  t: (key: string, options?: Record<string, unknown>) => string,
  readiness: CodexVoiceReadiness | null,
): string {
  if (readiness?.runtime_retired) return t("common:daemonErrors.runtime_retired");
  if (!readiness || readiness.analyst_runtime_available) return "";
  return t("codexVoiceAnalystRuntimeMissing", {
    runtime: RUNTIME_INFO[readiness.analyst_runtime]?.label || readiness.analyst_runtime,
  });
}

export function codexVoiceCallReadinessProblem(
  t: (key: string, options?: Record<string, unknown>) => string,
  readiness: CodexVoiceReadiness | null,
): string {
  if (microphoneNeedsSecureContext())
    return codexVoiceErrorText(t, "microphone_secure_context_required");
  if (!readiness) return "";
  // The host cannot use this provider at all: say why before any login hint.
  if (readiness.realtime_unavailable_reason)
    return codexVoiceErrorText(t, readiness.realtime_unavailable_reason);
  if (readiness.realtime_provider === "grok") {
    if (readiness.realtime_runtime_available === false) return t("codexVoiceGrokRuntimeRequired");
    return readiness.realtime_credentials_available ? "" : t("codexVoiceGrokLoginRequired");
  }
  if (readiness.realtime_credentials_available) return "";
  return t("codexVoiceCodexLoginRequired");
}

export function codexVoiceErrorText(
  t: (key: string, options?: Record<string, unknown>) => string,
  code: string,
  providerCode?: string,
) {
  const normalized = String(code || "unknown")
    .trim()
    .toLowerCase();
  if (isAcpAuthenticationCode(normalized) || normalized === "runtime_retired")
    return t(`common:daemonErrors.${normalized}`);
  if (isHermesStartProblemCode(normalized)) return chetHermesProblemText(t, normalized);
  if (normalized === "provider_error" && providerCode) {
    return t("codexVoiceErrors.provider_error_with_code", { code: providerCode });
  }
  return t(`codexVoiceErrors.${normalized}`, { defaultValue: t("codexVoiceErrors.unknown") });
}

/** Voice Analyst settings errors; an unknown code shows the host's detail. */
export function codexVoiceSettingsErrorText(
  t: (key: string, options?: Record<string, unknown>) => string,
  code: string,
  detail: string,
  details?: unknown,
) {
  if (code === "codex_voice_call_active") return t("codexVoiceAnalystSettingsCallActive");
  if (code === "codex_voice_settings_busy") return t("codexVoiceAnalystSettingsWorkActive");
  if (code === "codex_voice_settings_unavailable") return t("codexVoiceAnalystSettingsUnavailable");
  const known = chetStartFailureText(t, code, details);
  if (known) return known;
  if (isAcpAuthenticationCode(code)) {
    const guidance = codexVoiceErrorText(t, code);
    return (details as { previous_runtime_stopped?: unknown } | null | undefined)
      ?.previous_runtime_stopped === true
      ? t("codexVoiceAnalystSettingsPreviousStopped", { guidance })
      : guidance;
  }
  if (code === "codex_voice_settings_invalid") {
    return t("codexVoiceAnalystSettingsInvalid", { detail });
  }
  // Not retryable means the replacement had begun, so the saved settings may have changed.
  if (
    code === "codex_voice_recovery_pending" &&
    (details as { retryable?: unknown } | undefined)?.retryable === false
  ) {
    return codexVoiceErrorText(t, "codex_voice_settings_recovery_pending");
  }
  if (code === "codex_voice_restarting" || code === "codex_voice_recovery_pending") {
    return codexVoiceErrorText(t, code);
  }
  return detail;
}

export function codexVoiceWarningText(
  t: (key: string, options?: Record<string, unknown>) => string,
  code: string,
) {
  const normalized = String(code || "unknown")
    .trim()
    .toLowerCase();
  return t(`codexVoiceWarnings.${normalized}`, { defaultValue: t("codexVoiceWarnings.unknown") });
}

export function tailText(value: string, maxChars: number): string {
  return value.length > maxChars ? value.slice(value.length - maxChars) : value;
}
