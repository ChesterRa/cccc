import { commandLimitErrorText } from "../../utils/commandLimit";
import { previousRuntimeStopped, resumeRefusalErrorText } from "../../utils/resumeRefusal";
import { isAcpAuthenticationCode } from "../../utils/runtimeConfirmationKeys";

type SwitchError = { code: string; message: string; details?: unknown };
type Translate = (key: string, options?: Record<string, unknown>) => string;

/** Join translated sentences without inserting spaces after CJK punctuation. */
export function joinRuntimeSentences(parts: Array<string | null | undefined | false>): string {
  return parts.reduce<string>((joined, part) => {
    if (!part) return joined;
    if (!joined) return part;
    return `${joined}${/[。！？]$/.test(joined) ? "" : " "}${part}`;
  }, "");
}

/** Saved settings whose start was refused: say they are saved, then why. */
export function savedButRefusedText(
  error: unknown,
  reason: string,
  translate: (key: string) => string,
): string {
  // The reason itself says when the member has already stopped.
  const saved = previousRuntimeStopped(error) ? "common:saved" : "savedNotRestarted";
  return joinRuntimeSentences([translate(saved), reason]);
}

export function runtimeSwitchStartError(
  error: unknown,
  translate: (key: string) => string,
): string {
  // The switch is saved; the new runtime's saved conversation refused the start.
  const refusal = resumeRefusalErrorText(translate, error);
  if (refusal) return savedButRefusedText(error, refusal, translate);
  if (
    error &&
    typeof error === "object" &&
    "code" in error &&
    isAcpAuthenticationCode(error.code)
  ) {
    return joinRuntimeSentences([
      translate("runtimeSwitch.startError"),
      translate(`common:daemonErrors.${error.code}`),
    ]);
  }
  const message =
    error && typeof error === "object" && "message" in error && typeof error.message === "string"
      ? error.message.trim()
      : "";
  return joinRuntimeSentences([translate("runtimeSwitch.startError"), message]);
}

export function runtimeSwitchErrorMessage(error: SwitchError, translate: Translate): string {
  // Refused before the switch was saved: nothing changed, and New session
  // would act on the current runtime, so starting over goes through a switch
  // without a start.
  const refusal = resumeRefusalErrorText(translate, error, "common:resumeRefused.switchNext");
  if (refusal) return joinRuntimeSentences([translate("runtimeSwitch.failed"), refusal]);
  if (error.code === "actor_switch_unknown") return translate("runtimeSwitch.unknown");
  if (error.code === "actor_switch_conflict") return translate("runtimeSwitch.conflict");
  if (error.code === "actor_switch_pending") return translate("runtimeSwitch.previousPending");
  if (error.code === "actor_browser_busy") return translate("runtimeSwitch.browserBusy");
  if (error.code === "delivery_unresolved") return translate("runtimeSwitch.deliveryUnresolved");
  if (error.code === "actor_switch_incomplete") {
    const details =
      error.details && typeof error.details === "object"
        ? (error.details as Record<string, unknown>)
        : {};
    const key =
      {
        native: "runtimeSwitch.incompleteNative",
        web_model: "runtimeSwitch.incompleteWeb",
        not_running: "runtimeSwitch.incompleteStopped",
        restarted: "runtimeSwitch.incompleteRestarted",
        restart_failed: "runtimeSwitch.incompleteRestartFailed",
        unknown: "runtimeSwitch.incompleteUnknown",
      }[String(details.old_owner)] || "runtimeSwitch.failed";
    return joinRuntimeSentences([translate(key), error.message]);
  }
  return joinRuntimeSentences([
    translate("runtimeSwitch.failed"),
    commandLimitErrorText(translate, error) ?? error.message,
  ]);
}
