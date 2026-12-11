import { createRef } from "react";
import { vi } from "vite-plus/test";
import type { CodexVoiceSessionController } from "./useCodexVoiceSessionController";
import type { VoiceTargetView } from "../../services/api/codexVoice";

/** An idle, ready voice controller for component tests; override what a test is about. */
export function voiceController(
  overrides: Partial<CodexVoiceSessionController> = {},
): CodexVoiceSessionController {
  return {
    audioDeviceSnapshot: null,
    audioRef: createRef<HTMLAudioElement>(),
    phase: "idle",
    call: null,
    analyst: null,
    owned: false,
    checking: false,
    conversation: [],
    notificationPaused: false,
    microphoneMuted: false,
    playbackBlocked: false,
    outputStatus: { queued: 0, blocked: null },
    error: "",
    endNotice: "",
    analystError: "",
    recoveryOwners: [],
    refreshError: "",
    isStarting: false,
    isEngaged: false,
    externalCall: false,
    analystWorking: false,
    analystWarning: "",
    preferences: { voice: "cove", inputDeviceId: "", outputDeviceId: "" },
    supportedVoices: ["cove"],
    readiness: {
      analyst_runtime: "codex",
      analyst_runtime_available: true,
      supported_modes: ["assistant", "persona"],
      realtime_credentials_available: true,
    },
    updatePreferences: vi.fn(),
    updateAnalystSnapshot: vi.fn(),
    refresh: vi.fn(async () => undefined),
    start: vi.fn(async () => undefined),
    disconnect: vi.fn(async () => undefined),
    cancelInvestigation: vi.fn(async () => true),
    toggleMicrophone: vi.fn(),
    resumeAudio: vi.fn(async () => undefined),
    startNewAnalyst: vi.fn(async () => true),
    target: { kind: "chet", name: "Chet" },
    idleTarget: { kind: "chet", name: "Chet" },
    switching: null,
    canChooseTarget: true,
    syncUnboundAnalyst: vi.fn(async () => undefined),
    switchTarget: vi.fn(),
    callLog: [],
    launchCount: 0,
    providers: [],
    clearError: vi.fn(),
    clearAnalystError: vi.fn(),
    ...overrides,
  };
}

/** A member in another Group, as the host confirms a call target. */
export const REVIEW_TARGET: Extract<VoiceTargetView, { kind: "member" }> = {
  kind: "member",
  group_id: "g1",
  actor_id: "review",
  name: "Review",
  group_title: "Night shift",
  runtime: "codex",
};

/** This page's live call with Review. */
export function liveVoiceController(overrides: Partial<CodexVoiceSessionController> = {}) {
  return voiceController({
    phase: "listening",
    owned: true,
    isEngaged: true,
    call: {
      generation: "call-1",
      mode: "assistant",
      connected: true,
      voice: "cove",
      analyst_generation: null,
      target: REVIEW_TARGET,
      target_revision: 1,
    },
    target: REVIEW_TARGET,
    ...overrides,
  });
}
