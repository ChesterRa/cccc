// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, expect, it, vi } from "vite-plus/test";
import type { CodexVoiceReadiness } from "../../services/api";
import {
  codexVoiceCallReadinessProblem,
  codexVoiceReadinessProblem,
} from "./codexVoiceControllerText";

const fixture = vi.hoisted(() => ({ sessions: [] as Array<Record<string, unknown>> }));
vi.mock("react-i18next", () => ({ useTranslation: () => ({ t: (key: string) => key }) }));
vi.mock("../../services/api", () => ({
  // No snapshot arrives: the controller starts without a readiness problem.
  fetchActiveCodexVoiceCall: vi.fn(() => new Promise(() => undefined)),
  stopCodexVoiceCall: vi.fn(),
  cancelCodexVoiceAnalyst: vi.fn(),
  resetCodexVoiceAnalyst: vi.fn(),
}));
vi.mock("./codexVoiceSession", () => ({
  CodexVoiceBrowserSession: class {
    constructor(args: Record<string, unknown>) {
      fixture.sessions.push(args);
    }
    async start() {}
    async stop() {}
    audioPreferences() {
      return null;
    }
    readMemberTrialStatus() {
      return true;
    }
  },
}));

import {
  useCodexVoiceSessionController,
  type CodexVoiceSessionController,
} from "./useCodexVoiceSessionController";

afterEach(() => {
  fixture.sessions.length = 0;
});

async function mount() {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  const holder: { controller?: CodexVoiceSessionController } = {};
  function Host() {
    holder.controller = useCodexVoiceSessionController(true);
    return <audio ref={holder.controller.audioRef} />;
  }
  const host = document.createElement("div");
  document.body.appendChild(host);
  const root = createRoot(host);
  await act(async () => root.render(<Host />));
  return {
    controller: () => holder.controller!,
    unmount: async () => {
      await act(async () => root.unmount());
      host.remove();
    },
  };
}

it("starts an ordinary call exactly as before, with no trial option", async () => {
  const view = await mount();
  await act(async () => {
    await view.controller().start();
  });
  expect(fixture.sessions).toHaveLength(1);
  expect("memberTrial" in fixture.sessions[0]).toBe(false);
  await view.unmount();
});

it("passes the trial's Persona context and speech callback only through the trial start", async () => {
  const view = await mount();
  const onSpeech = vi.fn();
  const applicationContext = {
    id: "member-voice-trial",
    instructions: "listen",
    mode: "persona" as const,
  };
  await act(async () => {
    await view.controller().startMemberTrial({ applicationContext, onSpeech });
  });
  expect(fixture.sessions).toHaveLength(1);
  expect(fixture.sessions[0].memberTrial).toEqual({ applicationContext, onSpeech });
  await view.unmount();
});

it("lets the trial start when only Chet's runtime is missing, and not the ordinary call", () => {
  const t = (key: string) => key;
  const readiness = {
    supported_modes: ["assistant", "persona"],
    analyst_runtime: "codex",
    analyst_runtime_available: false,
    realtime_credentials_available: true,
  } as CodexVoiceReadiness;
  expect(codexVoiceReadinessProblem(t, readiness)).toBe("codexVoiceAnalystRuntimeMissing");
  expect(codexVoiceCallReadinessProblem(t, readiness)).toBe("");
});
