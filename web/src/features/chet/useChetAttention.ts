import type { CodexVoiceSessionController } from "../codexVoice/useCodexVoiceSessionController";
import { useUnattendedStore } from "../../stores/useUnattendedStore";

/**
 * Whether Chet itself needs the user: an approval, a warning, a failed Chet action, a start
 * problem, or unattended copies waiting for a Chet that cannot run. A call's own problems are
 * the call's and never count here.
 */
export function useChetAttention(
  controller: Pick<CodexVoiceSessionController, "analyst" | "analystError" | "readiness">,
  startProblem: boolean,
): boolean {
  const unattended = useUnattendedStore((state) => state.unattended?.enabled === true);
  const analyst = controller.analyst;
  return Boolean(
    controller.analystError ||
    analyst?.warning ||
    analyst?.phase === "needs_attention" ||
    (analyst?.permissions?.length ?? 0) > 0 ||
    startProblem ||
    (unattended &&
      (controller.readiness?.analyst_runtime_available === false ||
        controller.readiness?.runtime_retired === true)),
  );
}
