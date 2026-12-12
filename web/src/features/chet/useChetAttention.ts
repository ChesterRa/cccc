import type { CodexVoiceSessionController } from "../codexVoice/useCodexVoiceSessionController";
import { useUnattendedStore } from "../../stores/useUnattendedStore";
import { chetWarningNeedsUser } from "./chetWarnings";

/**
 * Whether Chet itself needs the user: an approval, a warning that asks for them, a failed Chet action, a
 * reason it takes no work (a start problem, or settings waiting for a restart), or unattended copies waiting for a Chet that cannot run. A call's own problems are
 * the call's and never count here.
 */
export function useChetAttention(
  controller: Pick<CodexVoiceSessionController, "analyst" | "analystError" | "readiness">,
  blocked: boolean,
): boolean {
  const unattended = useUnattendedStore((state) => state.unattended?.enabled === true);
  const analyst = controller.analyst;
  return Boolean(
    controller.analystError ||
    chetWarningNeedsUser(analyst?.warning) ||
    analyst?.phase === "needs_attention" ||
    (analyst?.permissions?.length ?? 0) > 0 ||
    blocked ||
    (unattended &&
      (controller.readiness?.analyst_runtime_available === false ||
        controller.readiness?.runtime_retired === true)),
  );
}
