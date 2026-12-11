import type { ApiResponse } from "../../../services/api/base";
import type { AssistantVoiceRecordingLeaseResult } from "../../../types";

export type VoiceRecordingLeaseConflict = {
  ownerId: string;
  groupId: string;
  groupTitle?: string;
  /** A realtime voice call holds the microphone; it belongs to no Group. */
  realtimeCall?: boolean;
};

export function voiceRecordingLeaseConflictFromDetails(
  details: unknown,
): VoiceRecordingLeaseConflict | null {
  const record = details && typeof details === "object" ? (details as Record<string, unknown>) : {};
  const active =
    record.active_lease && typeof record.active_lease === "object"
      ? (record.active_lease as Record<string, unknown>)
      : {};
  const ownerId = String(active.owner_id || "").trim();
  if (ownerId && active.capture_mode === "codex_voice") {
    return { ownerId, groupId: "", realtimeCall: true };
  }
  const groupId = String(active.group_id || "").trim();
  if (!ownerId || !groupId) return null;
  return { ownerId, groupId, groupTitle: String(active.group_title || "").trim() || undefined };
}

/** Why dictation cannot start while another recording holds the one microphone. */
export function voiceRecordingLeaseConflictMessage(
  t: (key: string, options?: Record<string, unknown>) => string,
  conflict: VoiceRecordingLeaseConflict,
): string {
  if (conflict.realtimeCall) {
    return t("voiceSecretaryRealtimeCallActive", {
      defaultValue:
        "A realtime voice call is using the microphone. End the call to start dictation.",
    });
  }
  return t("voiceSecretaryAnotherRecording", {
    groupId: conflict.groupTitle || conflict.groupId,
    defaultValue:
      "Voice Secretary is already recording in group {{groupId}}. Stop that recording before starting another one.",
  });
}

export function voiceRecordingLeaseIsDefinitelyLost(
  response: ApiResponse<AssistantVoiceRecordingLeaseResult>,
): boolean {
  if (response.ok) return Boolean(response.result.lost);
  return (
    response.error.code === "assistant_voice_recording_busy" ||
    response.error.code === "assistant_voice_recording_lease_lost"
  );
}
