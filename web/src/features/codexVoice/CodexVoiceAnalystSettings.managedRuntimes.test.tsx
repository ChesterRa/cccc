// @vitest-environment happy-dom
// Covers every non-Codex Runtime admitted to the shared Analyst settings path.

import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, expect, it, vi } from "vite-plus/test";
import { CodexVoiceAnalystSettings } from "./CodexVoiceAnalystSettings";
import type { CodexVoiceSessionController } from "./useCodexVoiceSessionController";

const api = vi.hoisted(() => ({
  fetchSettings: vi.fn(),
  listProfiles: vi.fn(),
  updateSettings: vi.fn(),
  upsertProfile: vi.fn(),
  copyVoiceSecrets: vi.fn(),
  updateProfileEnv: vi.fn(),
}));

vi.mock("react-i18next", () => {
  const t = (key: string) => key;
  return { useTranslation: () => ({ t }) };
});
vi.mock("../../services/api", () => ({
  fetchCodexVoiceAnalystSettings: api.fetchSettings,
  listActorProfiles: api.listProfiles,
  updateCodexVoiceAnalystSettings: api.updateSettings,
  upsertActorProfile: api.upsertProfile,
  copyVoiceAnalystPrivateEnvToProfile: api.copyVoiceSecrets,
  updateProfilePrivateEnv: api.updateProfileEnv,
}));

(globalThis as typeof globalThis & { IS_REACT_ACT_ENVIRONMENT: boolean }).IS_REACT_ACT_ENVIRONMENT =
  true;

afterEach(() => {
  Object.values(api).forEach((mock) => mock.mockReset());
  vi.restoreAllMocks();
  Reflect.deleteProperty(window, "confirm");
  document.body.innerHTML = "";
});

for (const candidate of [
  {
    runtime: "kilo",
    id: "voice-kilo",
    name: "Voice Kilo",
    label: "Kilo Code CLI",
    command: "kilo --model openai/gpt-5",
  },
  {
    runtime: "claude",
    id: "voice-claude",
    name: "Voice Claude",
    label: "Claude Code",
    command: "claude --model opus",
  },
  {
    runtime: "grok",
    id: "voice-grok",
    name: "Voice Grok",
    label: "Grok Build",
    command: "grok --model grok-code-fast-1",
  },
  {
    runtime: "opencode",
    id: "voice-opencode",
    name: "Voice OpenCode",
    label: "OpenCode",
    command: "opencode --model openai/gpt-5",
  },
  {
    runtime: "pi",
    id: "voice-pi",
    name: "Voice Pi",
    label: "Pi",
    command: "pi --model local/test-model",
  },
  {
    runtime: "kimi",
    runtime_mode: "acp",
    id: "voice-kimi",
    name: "Voice Kimi",
    label: "Kimi Code",
    command: "kimi --yolo",
  },
  {
    runtime: "auggie",
    runtime_mode: "acp",
    id: "voice-auggie",
    name: "Voice Auggie",
    label: "Auggie (Augment)",
    command: "auggie",
  },
  {
    runtime: "kiro",
    runtime_mode: "acp",
    id: "voice-kiro",
    name: "Voice Kiro",
    label: "Kiro CLI",
    command: "kiro-cli chat --trust-all-tools",
  },
  {
    runtime: "hermes",
    runtime_mode: "acp",
    id: "voice-hermes",
    name: "Voice Hermes",
    label: "Hermes Agent",
    command: "hermes --tui --yolo",
  },
  {
    runtime: "droid",
    runtime_mode: "acp",
    id: "voice-droid",
    name: "Voice Droid",
    label: "Droid",
    command: "droid --auto high",
  },
  {
    runtime: "vibe",
    runtime_mode: "acp",
    id: "voice-vibe",
    name: "Voice Vibe",
    label: "Mistral Vibe",
    previewLabel: "vibePreviewLabel",
    command: "vibe-acp",
  },
] as const) {
  it(`offers an admitted ${candidate.label} Runtime Profile and persists its runtime identity`, async () => {
    const settings = {
      runtime: "codex",
      command: [],
      profile_id: "",
      profile_scope: "global" as const,
      profile_owner: "",
    };
    api.fetchSettings.mockResolvedValue({ ok: true, result: { settings, environment_keys: [] } });
    api.listProfiles.mockResolvedValue({
      ok: true,
      result: {
        profiles: [
          {
            id: candidate.id,
            name: candidate.name,
            scope: "global",
            owner_id: "",
            runtime: candidate.runtime,
            ...("runtime_mode" in candidate ? { runtime_mode: candidate.runtime_mode } : {}),
            runner: "pty",
            command: candidate.command,
            submit: "enter",
            env: {},
            created_at: "2026-09-02T00:00:00Z",
            updated_at: "2026-09-02T00:00:00Z",
            revision: 1,
          },
        ],
      },
    });
    api.updateSettings.mockResolvedValue({
      ok: true,
      result: { analyst: null, restarted: false, started_new_session: true },
    });
    const host = document.createElement("div");
    document.body.appendChild(host);
    const root = createRoot(host);
    const controller = {
      isEngaged: false,
      analyst: null,
      readiness: {
        analyst_runtime: "codex",
        analyst_runtime_available: true,
        supported_modes: ["assistant", "persona"],
        realtime_credentials_available: true,
      },
      refresh: vi.fn(async () => undefined),
    } as unknown as CodexVoiceSessionController;
    await act(async () =>
      root.render(<CodexVoiceAnalystSettings active controller={controller} />),
    );
    await act(async () => undefined);

    const buttons = [...host.querySelectorAll("button")];
    await act(async () =>
      buttons.find((button) => button.textContent === "fromActorProfile")?.click(),
    );
    expect(host.textContent).toContain(candidate.name);
    expect(host.textContent).toContain(
      "previewLabel" in candidate ? candidate.previewLabel : candidate.label,
    );
    if (candidate.runtime === "opencode" || candidate.runtime === "kilo") {
      expect(host.textContent).toContain("opencodeManagedModelHint");
    } else {
      expect(host.textContent).not.toContain("opencodeManagedModelHint");
    }
    const confirm = vi.fn(() => true);
    Object.defineProperty(window, "confirm", { configurable: true, value: confirm });
    controller.analyst =
      candidate.runtime === "vibe"
        ? ({ tui_ready: false, structured: true } as never)
        : ({ tui_ready: true } as never);
    await act(async () =>
      buttons.find((button) => button.textContent === "codexVoiceAnalystSettingsSave")?.click(),
    );

    expect(confirm).toHaveBeenCalledWith("codexVoiceAnalystIdentityChangeConfirm");
    expect(api.updateSettings).toHaveBeenCalledWith({
      settings: { ...settings, command: "", profile_id: candidate.id },
      environmentSet: {},
      environmentUnset: [],
      environmentClear: false,
      discardCurrentWork: false,
    });
    await act(async () => root.unmount());
  });
}
