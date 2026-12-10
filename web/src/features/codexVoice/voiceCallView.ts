import type { VoiceTargetView } from "../../services/api/codexVoice";
import type { CodexVoiceSessionController } from "./useCodexVoiceSessionController";

/**
 * What the voice entry shows, in one word. "switching" keeps the confirmed target on screen
 * while a switch waits for the host; "elsewhere" is a call held by another browser tab;
 * "attention" is a running call that needs a look (an error, or playback the browser blocked).
 */
export type VoiceCallState =
  | "idle"
  | "connecting"
  | "listening"
  | "speaking"
  | "switching"
  | "elsewhere"
  | "attention"
  | "stopping"
  | "failed";

export function voiceCallState(
  controller: Pick<
    CodexVoiceSessionController,
    "isEngaged" | "externalCall" | "switching" | "phase" | "error" | "owned" | "playbackBlocked"
  >,
): VoiceCallState {
  // With no call, any call error left standing is shown, as the call status does: a call the
  // host ended after a problem leaves the phase idle, and hanging up clears the error first.
  if (!controller.isEngaged) return controller.error ? "failed" : "idle";
  if (controller.externalCall) return "elsewhere";
  // The panel says what and offers the fix; the entry only has to be noticed.
  if (controller.error || (controller.owned && controller.playbackBlocked)) return "attention";
  if (controller.switching) return "switching";
  switch (controller.phase) {
    case "preparing":
    case "connecting":
      return "connecting";
    case "stopping":
      return "stopping";
    case "speaking":
      return "speaking";
    default:
      return "listening";
  }
}

/** The target's own name and, for a member, its Group; Chet has no Group. */
export function voiceTargetParts(target: VoiceTargetView): { name: string; group: string } {
  if (target.kind === "chet") return { name: "Chet", group: "" };
  return { name: target.name, group: target.group_title || target.group_id };
}
