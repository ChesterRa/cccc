import { describe, expect, it } from "vite-plus/test";

import en from "../../../i18n/locales/en/chat.json";
import ja from "../../../i18n/locales/ja/chat.json";
import zh from "../../../i18n/locales/zh/chat.json";
import {
  voiceRecordingLeaseConflictFromDetails,
  voiceRecordingLeaseConflictMessage,
  voiceRecordingLeaseIsDefinitelyLost,
} from "./voiceRecordingLease";

describe("voiceRecordingLeaseIsDefinitelyLost", () => {
  it("keeps the local lease during transient heartbeat failures", () => {
    expect(
      voiceRecordingLeaseIsDefinitelyLost({
        ok: false,
        error: { code: "network_error", message: "temporary failure" },
      }),
    ).toBe(false);
  });

  it("recognizes explicit lease loss", () => {
    expect(
      voiceRecordingLeaseIsDefinitelyLost({
        ok: true,
        result: {
          group_id: "g1",
          action: "heartbeat",
          acquired: false,
          released: false,
          lost: true,
        },
      }),
    ).toBe(true);
    expect(
      voiceRecordingLeaseIsDefinitelyLost({
        ok: false,
        error: { code: "assistant_voice_recording_lease_lost", message: "lease lost" },
      }),
    ).toBe(true);
  });
});

describe("voiceRecordingLeaseConflictFromDetails", () => {
  it("normalizes the active recording owner and group", () => {
    expect(
      voiceRecordingLeaseConflictFromDetails({
        active_lease: {
          owner_id: " owner ",
          group_id: " original-group ",
          group_title: " Original ",
        },
      }),
    ).toEqual({ ownerId: "owner", groupId: "original-group", groupTitle: "Original" });
  });
});

describe("a realtime voice call holding the microphone", () => {
  // The call's lease as the daemon publishes it: no Group, so no group_id or title.
  const callLease = {
    active_lease: {
      owner_id: "codex-voice:0123456789abcdef",
      capture_mode: "codex_voice",
      recognition_backend: "codex_realtime",
      dispatch_target: "voice_relay",
      by: "user",
    },
  };

  it("is a conflict with the call, not an unknown failure", () => {
    expect(voiceRecordingLeaseConflictFromDetails(callLease)).toEqual({
      ownerId: "codex-voice:0123456789abcdef",
      groupId: "",
      realtimeCall: true,
    });
  });

  it.each([en, zh, ja])(
    "says the call is using the microphone, and keeps Group conflicts",
    (locale) => {
      const t = (key: string, options?: Record<string, unknown>) =>
        (locale[key as keyof typeof locale] as string).replace(
          "{{groupId}}",
          String(options?.groupId),
        );
      const call = voiceRecordingLeaseConflictFromDetails(callLease)!;
      expect(voiceRecordingLeaseConflictMessage(t, call)).toBe(
        locale.voiceSecretaryRealtimeCallActive,
      );
      const group = voiceRecordingLeaseConflictFromDetails({
        active_lease: { owner_id: "tab-2", group_id: "g1", group_title: "Night shift" },
      })!;
      expect(group.realtimeCall).toBeUndefined();
      expect(voiceRecordingLeaseConflictMessage(t, group)).toContain("Night shift");
    },
  );
});
