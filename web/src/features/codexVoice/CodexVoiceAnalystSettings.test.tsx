// @vitest-environment happy-dom

import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, describe, expect, it, vi } from "vite-plus/test";
import { useCodexVoiceAnalystSettings } from "./useCodexVoiceAnalystSettings";
import { CodexVoiceAnalystSettings } from "./CodexVoiceAnalystSettings";
import type { CodexVoiceSessionController } from "./useCodexVoiceSessionController";
import { structuredVoiceRuntimes } from "../voice/voiceRuntimeOptions";

const api = vi.hoisted(() => ({
  fetchSettings: vi.fn(),
  listProfiles: vi.fn(),
  updateSettings: vi.fn(),
  upsertProfile: vi.fn(),
  copyVoiceSecrets: vi.fn(),
  updateProfileEnv: vi.fn(),
  fetchRuntimes: vi.fn(),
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
  fetchRuntimes: api.fetchRuntimes,
}));

(globalThis as typeof globalThis & { IS_REACT_ACT_ENVIRONMENT: boolean }).IS_REACT_ACT_ENVIRONMENT =
  true;

const customSettings = {
  runtime: "codex",
  command: [],
  profile_id: "",
  profile_scope: "global" as const,
  profile_owner: "",
};

afterEach(() => {
  api.fetchSettings.mockReset();
  api.listProfiles.mockReset();
  api.updateSettings.mockReset();
  api.upsertProfile.mockReset();
  api.copyVoiceSecrets.mockReset();
  api.updateProfileEnv.mockReset();
  api.fetchRuntimes.mockReset();
  vi.restoreAllMocks();
  Reflect.deleteProperty(window, "confirm");
  Reflect.deleteProperty(window, "prompt");
  document.body.innerHTML = "";
});

function controller(
  overrides: Partial<CodexVoiceSessionController> = {},
): CodexVoiceSessionController {
  return {
    isEngaged: false,
    analyst: null,
    readiness: {
      analyst_runtime: "codex",
      analyst_runtime_available: true,
      supported_modes: ["assistant", "persona"],
      realtime_credentials_available: true,
    },
    refresh: vi.fn(async () => undefined),
    ...overrides,
  } as unknown as CodexVoiceSessionController;
}

function buttonWithText(container: HTMLElement, text: string): HTMLButtonElement {
  const button = [...container.querySelectorAll("button")].find(
    (candidate) => candidate.textContent?.trim() === text,
  );
  if (!(button instanceof HTMLButtonElement)) throw new Error(`button not found: ${text}`);
  return button;
}

async function renderSettings(sessionController = controller()) {
  const host = document.createElement("div");
  document.body.appendChild(host);
  const root = createRoot(host);
  await act(async () =>
    root.render(<CodexVoiceAnalystSettings active controller={sessionController} />),
  );
  await act(async () => undefined);
  return { host, root };
}

describe("CodexVoiceAnalystSettings", () => {
  it("lists what the host has first, looking again each time it opens", async () => {
    api.fetchSettings.mockResolvedValue({
      ok: true,
      result: { settings: customSettings, environment_keys: [] },
    });
    api.listProfiles.mockResolvedValue({ ok: true, result: { profiles: [] } });
    const open = async (...installed: string[]) => {
      api.fetchRuntimes.mockResolvedValue({
        ok: true,
        result: {
          runtimes: structuredVoiceRuntimes.map((name) => ({
            name,
            available: installed.includes(name),
            ...(name === "vibe" ? { mode_availability: { default: true, acp: false } } : {}),
          })),
        },
      });
      const { host, root } = await renderSettings();
      await act(async () =>
        host.querySelector<HTMLButtonElement>('button[role="combobox"]')!.click(),
      );
      const options = [...document.querySelectorAll<HTMLElement>('[role="option"]')];
      expect(options).toHaveLength(structuredVoiceRuntimes.length);
      expect(options.some((option) => option.getAttribute("aria-disabled") === "true")).toBe(false);
      const shown = options.map((option) => option.textContent);
      await act(async () => root.unmount());
      document.body.innerHTML = "";
      return shown;
    };
    expect((await open("claude")).slice(0, 2)).toEqual(["Claude Code", "Antigravity CLI (ACP)"]);
    // One installed since is there the next time the settings open.
    expect((await open("claude", "opencode")).slice(0, 2)).toEqual(["Claude Code", "OpenCode"]);
  });

  it.each([
    ["pi", undefined, "pi"],
    ["kimi", "acp", "kimi --auto"],
    ["auggie", "acp", "auggie"],
    ["kiro", "acp", "kiro-cli chat --trust-all-tools"],
    ["hermes", "acp", "hermes --tui --yolo"],
    ["droid", "acp", "droid --auto high"],
  ] as const)(
    "preserves %s's admitted surface while saving a custom launch command",
    async (runtime, runtimeMode, defaultCommand) => {
      const settings = {
        ...customSettings,
        runtime,
        ...(runtimeMode ? { runtime_mode: runtimeMode } : {}),
      };
      api.fetchSettings.mockResolvedValue({ ok: true, result: { settings, environment_keys: [] } });
      api.listProfiles.mockResolvedValue({ ok: true, result: { profiles: [] } });
      api.updateSettings.mockResolvedValue({
        ok: true,
        result: { analyst: null, restarted: false, started_new_session: false },
      });
      const { host, root } = await renderSettings();
      expect(host.textContent).toContain(defaultCommand);
      const toggle = host.querySelector<HTMLInputElement>('input[type="checkbox"]')!;
      await act(async () => toggle.click());
      await act(async () => buttonWithText(host, "codexVoiceAnalystSettingsSave").click());
      expect(api.updateSettings).toHaveBeenCalledWith({
        settings: { ...settings, command: defaultCommand },
        environmentSet: {},
        environmentUnset: [],
        environmentClear: false,
        discardCurrentWork: false,
      });
      await act(async () => root.unmount());
    },
  );
  it.each([{ command: [] }, { command: ["agy"] }])(
    "shows the Antigravity YOLO default without rewriting the saved command %j",
    async ({ command }) => {
      const settings = { ...customSettings, runtime: "antigravity", runtime_mode: "acp", command };
      api.fetchSettings.mockResolvedValue({ ok: true, result: { settings, environment_keys: [] } });
      api.listProfiles.mockResolvedValue({ ok: true, result: { profiles: [] } });
      api.updateSettings.mockResolvedValue({
        ok: true,
        result: { analyst: null, restarted: false, started_new_session: false },
      });
      const { host, root } = await renderSettings();
      const toggle = host.querySelector('input[type="checkbox"]');
      if (!(toggle instanceof HTMLInputElement)) throw new Error("default command toggle missing");
      expect(toggle.checked).toBe(command.length === 0);
      const input = host.querySelector('input[placeholder="agy --dangerously-skip-permissions"]');
      if (command.length) {
        expect(input).toBeInstanceOf(HTMLInputElement);
        expect((input as HTMLInputElement).value).toBe("agy");
      } else {
        expect(host.textContent).toContain("agy --dangerously-skip-permissions");
        expect(input).toBeNull();
      }
      expect(api.updateSettings).not.toHaveBeenCalled();

      await act(async () => toggle.click());
      await act(async () => buttonWithText(host, "codexVoiceAnalystSettingsSave").click());
      expect(api.updateSettings).toHaveBeenCalledWith({
        settings: {
          ...settings,
          command: command.length ? "" : "agy --dangerously-skip-permissions",
        },
        environmentSet: {},
        environmentUnset: [],
        environmentClear: false,
        discardCurrentWork: false,
      });
      await act(async () => root.unmount());
    },
  );

  it("refreshes a clean form on return so another settings change does not stay hidden", async () => {
    api.fetchSettings
      .mockResolvedValueOnce({
        ok: true,
        result: { settings: customSettings, environment_keys: [] },
      })
      .mockResolvedValueOnce({
        ok: true,
        result: { settings: { ...customSettings, runtime: "claude" }, environment_keys: [] },
      });
    api.listProfiles.mockResolvedValue({ ok: true, result: { profiles: [] } });
    const sessionController = controller();
    const { host, root } = await renderSettings(sessionController);
    await act(async () =>
      root.render(<CodexVoiceAnalystSettings active={false} controller={sessionController} />),
    );
    await act(async () =>
      root.render(<CodexVoiceAnalystSettings active controller={sessionController} />),
    );
    expect(api.fetchSettings).toHaveBeenCalledTimes(2);
    expect(host.querySelector('[role="combobox"]')?.textContent).toContain("Claude");
    expect(host.textContent).not.toContain("codexVoiceUnsavedChanges");
    await act(async () => root.unmount());
  });
  it.each([true, false])(
    "preserves unsaved drafts across tab changes (profiles loaded: %s) until discarded",
    async (profilesOk) => {
      api.fetchSettings.mockResolvedValue({
        ok: true,
        result: { settings: customSettings, environment_keys: [] },
      });
      api.listProfiles.mockResolvedValue(
        profilesOk
          ? { ok: true, result: { profiles: [] } }
          : { ok: false, error: { message: "unavailable" } },
      );
      const sessionController = controller();
      const { host, root } = await renderSettings(sessionController);
      const toggle = host.querySelector<HTMLInputElement>('input[type="checkbox"]')!;
      await act(async () => toggle.click());
      expect(toggle.checked).toBe(false);
      await act(async () =>
        root.render(<CodexVoiceAnalystSettings active={false} controller={sessionController} />),
      );
      await act(async () =>
        root.render(<CodexVoiceAnalystSettings active controller={sessionController} />),
      );
      expect(api.fetchSettings).toHaveBeenCalledOnce();
      expect(toggle.checked).toBe(false);
      expect(host.textContent).toContain("codexVoiceUnsavedChanges");
      expect(api.updateSettings).not.toHaveBeenCalled();
      await act(async () => buttonWithText(host, "codexVoiceDiscardChanges").click());
      expect(toggle.checked).toBe(true);
      expect(host.textContent).not.toContain("codexVoiceUnsavedChanges");
      await act(async () => root.unmount());
    },
  );
  it("allows an explicit runtime switch while Analyst work is still active", async () => {
    api.fetchSettings.mockResolvedValue({
      ok: true,
      result: { settings: customSettings, environment_keys: [] },
    });
    api.listProfiles.mockResolvedValue({ ok: true, result: { profiles: [] } });
    api.updateSettings.mockResolvedValue({
      ok: true,
      result: { analyst: null, restarted: true, started_new_session: true, discarded_work: true },
    });
    const confirm = vi.fn(() => true);
    Object.defineProperty(window, "confirm", { configurable: true, value: confirm });
    const { host, root } = await renderSettings(
      controller({
        analyst: {
          generation: "analyst-1",
          tui_ready: true,
          phase: "working",
          last_result: "",
          warning: "",
        },
      }),
    );

    const toggle = host.querySelector('input[type="checkbox"]');
    if (!(toggle instanceof HTMLInputElement)) throw new Error("default command toggle not found");
    await act(async () => toggle.click());

    expect(host.textContent).toContain("codexVoiceAnalystSettingsWorkActive");
    const save = buttonWithText(host, "codexVoiceAnalystSettingsApplyRestart");
    expect(save.disabled).toBe(false);
    await act(async () => save.click());

    expect(confirm).toHaveBeenCalledOnce();
    expect(confirm).toHaveBeenCalledWith("codexVoiceAnalystSettingsDiscardConfirm");
    expect(api.updateSettings).toHaveBeenCalledWith({
      settings: { ...customSettings, command: "codex" },
      environmentSet: {},
      environmentUnset: [],
      environmentClear: false,
      discardCurrentWork: true,
    });
    await act(async () => root.unmount());
  });

  it("uses the same runtime mode and private environment controls as Actor editing", async () => {
    api.fetchSettings.mockResolvedValue({
      ok: true,
      result: { settings: customSettings, environment_keys: ["OPENAI_API_KEY"] },
    });
    api.listProfiles.mockResolvedValue({ ok: true, result: { profiles: [] } });

    const { host, root } = await renderSettings();

    expect(host.textContent).toContain("creationMode");
    expect(host.textContent).toContain("customAgent");
    expect(host.textContent).toContain("fromActorProfile");
    expect(host.textContent).toContain("useRuntimeDefaultCommand");
    expect(host.textContent).toContain("secretManager.addVariable");
    expect(host.textContent).toContain("secretManager.batchPaste");
    expect(host.querySelector("details")?.open).toBe(false);
    await act(async () => buttonWithText(host, "fromActorProfile").click());
    expect(host.textContent).toContain("codexVoiceAnalystCompatibleProfilesEmpty");
    expect(host.textContent).not.toContain("secretManager.addVariable");
    await act(async () => root.unmount());
  });

  it("shows the temporary OpenCode model synchronization guidance only for OpenCode", async () => {
    api.fetchSettings.mockResolvedValue({
      ok: true,
      result: { settings: { ...customSettings, runtime: "opencode" }, environment_keys: [] },
    });
    api.listProfiles.mockResolvedValue({ ok: true, result: { profiles: [] } });

    const { host, root } = await renderSettings();

    expect(host.textContent).toContain("opencodeManagedModelHint");
    await act(async () => root.unmount());
  });

  it("lets the user replace the runtime default with an editable explicit command", async () => {
    api.fetchSettings.mockResolvedValue({
      ok: true,
      result: { settings: customSettings, environment_keys: [] },
    });
    api.listProfiles.mockResolvedValue({ ok: true, result: { profiles: [] } });
    api.updateSettings.mockResolvedValue({
      ok: true,
      result: { analyst: null, restarted: false, started_new_session: false },
    });

    const { host, root } = await renderSettings();
    const toggle = host.querySelector('input[type="checkbox"]');
    if (!(toggle instanceof HTMLInputElement)) throw new Error("default command toggle not found");
    expect(toggle.checked).toBe(true);

    await act(async () => toggle.click());

    expect(toggle.checked).toBe(false);
    const command = host.querySelector('input[placeholder="codex"]');
    expect(command).toBeInstanceOf(HTMLInputElement);
    expect((command as HTMLInputElement).value).toBe("codex");
    await act(async () => buttonWithText(host, "codexVoiceAnalystSettingsSave").click());
    expect(api.updateSettings).toHaveBeenCalledWith({
      settings: { ...customSettings, command: "codex" },
      environmentSet: {},
      environmentUnset: [],
      environmentClear: false,
      discardCurrentWork: false,
    });
    await act(async () => root.unmount());
  });

  it("sends the shared clear-all draft as one atomic Voice settings update", async () => {
    api.fetchSettings.mockResolvedValue({
      ok: true,
      result: { settings: customSettings, environment_keys: ["OPENAI_API_KEY"] },
    });
    api.listProfiles.mockResolvedValue({ ok: true, result: { profiles: [] } });
    api.updateSettings.mockResolvedValue({
      ok: true,
      result: { analyst: null, restarted: false, started_new_session: false },
    });
    const { host, root } = await renderSettings();

    await act(async () => buttonWithText(host, "secretManager.clearAllAction").click());
    await act(async () => buttonWithText(host, "codexVoiceAnalystSettingsSave").click());

    expect(api.updateSettings).toHaveBeenCalledWith({
      settings: { ...customSettings, command: "" },
      environmentSet: {},
      environmentUnset: [],
      environmentClear: true,
      discardCurrentWork: false,
    });
    await act(async () => root.unmount());
  });

  it("binds a Codex Runtime Profile without copying its command or secrets", async () => {
    api.fetchSettings.mockResolvedValue({
      ok: true,
      result: { settings: customSettings, environment_keys: ["CUSTOM_SECRET"] },
    });
    api.listProfiles.mockResolvedValue({
      ok: true,
      result: {
        profiles: [
          {
            id: "voice-codex",
            name: "Voice Codex",
            scope: "global",
            owner_id: "",
            runtime: "codex",
            runner: "pty",
            command: "codex --profile voice",
            submit: "enter",
            env: {},
            created_at: "2026-09-01T00:00:00Z",
            updated_at: "2026-09-01T00:00:00Z",
            revision: 1,
          },
        ],
      },
    });
    api.updateSettings.mockResolvedValue({
      ok: true,
      result: { analyst: null, restarted: false, started_new_session: false },
    });
    const { host, root } = await renderSettings();

    await act(async () => buttonWithText(host, "fromActorProfile").click());
    expect(host.textContent).toContain("Voice Codex");
    expect(host.textContent).toContain("codex --profile voice");
    expect(host.textContent).toContain("codexVoiceAnalystProfileDetails");
    expect(host.querySelector("details")?.open).toBe(false);
    expect(host.textContent).not.toContain("secretManager.addVariable");
    await act(async () => buttonWithText(host, "codexVoiceAnalystSettingsSave").click());

    expect(api.updateSettings).toHaveBeenCalledWith({
      settings: { ...customSettings, command: "", profile_id: "voice-codex" },
      environmentSet: {},
      environmentUnset: [],
      environmentClear: false,
      discardCurrentWork: false,
    });
    await act(async () => root.unmount());
  });

  it.each(["none", "copy", "environment"])(
    "saves Analyst draft and retries a %s failure against the same Profile",
    async (failure) => {
      api.fetchSettings.mockResolvedValue({
        ok: true,
        result: { settings: customSettings, environment_keys: ["ZAI_API_KEY"] },
      });
      api.listProfiles.mockResolvedValue({ ok: true, result: { profiles: [] } });
      const profile = {
        id: "voice-zai",
        name: "Voice ZAI",
        scope: "global",
        owner_id: "",
        runtime: "codex",
        runner: "pty",
        command: [],
        submit: "enter",
        env: {},
        created_at: "2026-09-02T00:00:00Z",
        updated_at: "2026-09-02T00:00:00Z",
        revision: 1,
      };
      api.upsertProfile.mockResolvedValue({ ok: true, result: { profile } });
      api.copyVoiceSecrets.mockResolvedValue({
        ok: true,
        result: { profile_id: profile.id, keys: ["ZAI_API_KEY"] },
      });
      api.updateProfileEnv.mockResolvedValue({
        ok: true,
        result: { profile_id: profile.id, keys: [] },
      });
      api.updateSettings.mockResolvedValue({
        ok: true,
        result: { analyst: null, restarted: false, started_new_session: false },
      });
      if (failure === "copy")
        api.copyVoiceSecrets.mockResolvedValueOnce({
          ok: false,
          error: { message: "copy failed" },
        });
      if (failure === "environment")
        api.updateProfileEnv.mockResolvedValueOnce({
          ok: false,
          error: { message: "environment failed" },
        });
      Object.defineProperty(window, "prompt", {
        configurable: true,
        value: vi.fn().mockReturnValue("Voice ZAI"),
      });
      const { host, root } = await renderSettings();

      await act(async () => buttonWithText(host, "secretManager.clearAllAction").click());
      await act(async () => buttonWithText(host, "addToActorProfiles").click());
      if (failure !== "none") {
        expect(host.textContent).toContain("codexVoiceAnalystProfileSaveFailed");
        await act(async () => buttonWithText(host, "addToActorProfiles").click());
        expect(api.upsertProfile.mock.calls[1][0].id).toBe("voice-zai");
        expect(api.upsertProfile.mock.calls[1][1]).toBe(1);
        expect(window.prompt).toHaveBeenCalledTimes(1);
        expect(api.copyVoiceSecrets).toHaveBeenCalledTimes(failure === "copy" ? 2 : 1);
      }

      expect(api.upsertProfile).toHaveBeenCalledWith(
        {
          id: undefined,
          name: "Voice ZAI",
          runtime: "codex",
          command: "",
          submit: "enter",
          env: {},
        },
        undefined,
      );
      expect(api.copyVoiceSecrets).toHaveBeenCalledWith("voice-zai");
      expect(api.updateProfileEnv).toHaveBeenCalledWith("voice-zai", {}, [], true, {
        scope: "global",
        ownerId: "",
      });
      expect(host.textContent).toContain("codexVoiceAnalystProfileCreated");

      await act(async () => buttonWithText(host, "codexVoiceAnalystSettingsSave").click());
      expect(api.updateSettings).toHaveBeenCalledWith({
        settings: { ...customSettings, command: "", profile_id: "voice-zai" },
        environmentSet: {},
        environmentUnset: [],
        environmentClear: false,
        discardCurrentWork: false,
      });
      await act(async () => root.unmount());
    },
  );

  it("refreshes a partially created Profile's environment after saving the Analyst draft", async () => {
    let analystEnvironment: Record<string, string> = { ZAI_API_KEY: "fixture-value" };
    let profileEnvironment: Record<string, string> = {};
    api.fetchSettings.mockImplementation(async () => ({
      ok: true,
      result: { settings: customSettings, environment_keys: Object.keys(analystEnvironment) },
    }));
    api.listProfiles.mockResolvedValue({ ok: true, result: { profiles: [] } });
    const profile = {
      id: "voice-zai",
      name: "Voice ZAI",
      scope: "global",
      owner_id: "",
      runtime: "codex",
      runner: "pty",
      command: [],
      submit: "enter",
      env: {},
      revision: 1,
    };
    api.upsertProfile.mockResolvedValue({ ok: true, result: { profile } });
    api.copyVoiceSecrets.mockImplementation(async () => {
      profileEnvironment = { ...analystEnvironment };
      return {
        ok: true,
        result: { profile_id: profile.id, keys: Object.keys(profileEnvironment) },
      };
    });
    api.updateProfileEnv.mockResolvedValueOnce({
      ok: false,
      error: { message: "environment failed" },
    });
    api.updateSettings.mockImplementation(async (request) => {
      if (request.environmentClear) analystEnvironment = {};
      return { ok: true, result: { analyst: null, restarted: false, started_new_session: false } };
    });
    Object.defineProperty(window, "prompt", {
      configurable: true,
      value: vi.fn().mockReturnValue("Voice ZAI"),
    });
    const { host, root } = await renderSettings();

    await act(async () => buttonWithText(host, "secretManager.clearAllAction").click());
    await act(async () => buttonWithText(host, "addToActorProfiles").click());
    expect(host.textContent).toContain("codexVoiceAnalystProfileSaveFailed");
    expect(Object.keys(profileEnvironment)).toEqual(["ZAI_API_KEY"]);

    await act(async () => buttonWithText(host, "codexVoiceAnalystSettingsSave").click());
    expect(analystEnvironment).toEqual({});
    expect(host.textContent).not.toContain("codexVoiceUnsavedChanges");
    await act(async () => buttonWithText(host, "addToActorProfiles").click());

    expect(host.textContent).toContain("codexVoiceAnalystProfileCreated");
    expect(profileEnvironment).toEqual({});
    expect(api.copyVoiceSecrets).toHaveBeenCalledTimes(2);
    expect(api.updateProfileEnv).toHaveBeenCalledTimes(1);
    expect(api.upsertProfile.mock.calls[1][0].id).toBe(profile.id);
    expect(api.upsertProfile.mock.calls[1][1]).toBe(profile.revision);
    expect(window.prompt).toHaveBeenCalledTimes(1);
    await act(async () => root.unmount());
  });

  it("recovers the full settings form when a failed initial load is refreshed", async () => {
    api.fetchSettings
      .mockResolvedValueOnce({
        ok: false,
        error: { code: "codex_voice_settings_unavailable", message: "load failed" },
      })
      .mockResolvedValueOnce({
        ok: true,
        result: { settings: customSettings, environment_keys: ["OPENAI_API_KEY"] },
      });
    api.listProfiles.mockResolvedValue({ ok: true, result: { profiles: [] } });
    const { host, root } = await renderSettings();

    expect(host.textContent).toContain("codexVoiceAnalystSettingsUnavailable");
    const refresh = host.querySelector('button[aria-label="refreshConfiguredKeys"]');
    if (!(refresh instanceof HTMLButtonElement)) throw new Error("refresh button not found");
    await act(async () => refresh.click());

    expect(host.textContent).not.toContain("codexVoiceAnalystSettingsUnavailable");
    expect(host.textContent).toContain("OPENAI_API_KEY");
    await act(async () => root.unmount());
  });
});

it("offers Pi Profiles and only the controlled modes of optional ACP runtimes to Voice Analyst", async () => {
  api.fetchSettings.mockResolvedValue({
    ok: true,
    result: { settings: customSettings, environment_keys: [] },
  });
  api.listProfiles.mockResolvedValue({
    ok: true,
    result: {
      profiles: [
        { id: "pi", runtime: "pi", runtime_mode: "default" },
        { id: "kimi-native", runtime: "kimi", runtime_mode: "default" },
        { id: "kimi-acp", runtime: "kimi", runtime_mode: "acp" },
        { id: "auggie-native", runtime: "auggie", runtime_mode: "default" },
        { id: "auggie-acp", runtime: "auggie", runtime_mode: "acp" },
        { id: "kiro-native", runtime: "kiro", runtime_mode: "default" },
        { id: "kiro-acp", runtime: "kiro", runtime_mode: "acp" },
        // Chet runs Hermes in its terminal with the Gateway, whichever mode was saved.
        { id: "hermes-native", runtime: "hermes", runtime_mode: "default" },
        { id: "hermes-acp", runtime: "hermes", runtime_mode: "acp" },
        { id: "droid-native", runtime: "droid", runtime_mode: "default" },
        { id: "droid-acp", runtime: "droid", runtime_mode: "acp" },
        // Grok runs one command in either mode; Profiles saved before its mode choice are default.
        { id: "grok-native", runtime: "grok", runtime_mode: "default" },
        { id: "grok-acp", runtime: "grok", runtime_mode: "acp" },
      ],
    },
  });
  let form!: ReturnType<typeof useCodexVoiceAnalystSettings>;
  const sessionController = controller();
  function Harness() {
    form = useCodexVoiceAnalystSettings(true, sessionController);
    return null;
  }
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  try {
    await act(async () => root.render(<Harness />));
    expect(form.compatibleProfiles.map((profile) => profile.id)).toEqual([
      "pi",
      "kimi-acp",
      "auggie-acp",
      "kiro-acp",
      "hermes-native",
      "hermes-acp",
      "droid-acp",
      "grok-native",
      "grok-acp",
    ]);
  } finally {
    await act(async () => root.unmount());
    host.remove();
  }
});

it("keeps the saved retired Profile visible and picks only active ones by default", async () => {
  api.fetchSettings.mockResolvedValue({
    ok: true,
    result: {
      settings: { ...customSettings, runtime: "cursor", profile_id: "saved-cursor" },
      environment_keys: [],
    },
  });
  api.listProfiles.mockResolvedValue({
    ok: true,
    result: {
      profiles: [
        { id: "saved-cursor", runtime: "cursor", runtime_mode: "acp" },
        { id: "other-cursor", runtime: "cursor", runtime_mode: "acp" },
        { id: "kimi-acp", runtime: "kimi", runtime_mode: "acp" },
      ],
    },
  });
  let form!: ReturnType<typeof useCodexVoiceAnalystSettings>;
  const sessionController = controller();
  function Harness() {
    form = useCodexVoiceAnalystSettings(true, sessionController);
    return null;
  }
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  try {
    await act(async () => root.render(<Harness />));
    expect(form.compatibleProfiles.map((profile) => profile.id)).toEqual([
      "saved-cursor",
      "kimi-acp",
    ]);
    expect(form.selectedProfile?.id).toBe("saved-cursor");
    expect(form.hasChanges).toBe(false);
    await act(async () => form.changeMode("custom"));
    await act(async () => form.changeMode("profile"));
    expect(form.settings.profile_id).toBe("kimi-acp");
  } finally {
    await act(async () => root.unmount());
    host.remove();
  }
});

it("reads a retired runtime back unchanged and drops its command on a switch", async () => {
  api.fetchSettings.mockResolvedValue({
    ok: true,
    result: {
      settings: { ...customSettings, runtime: "cursor", command: ["cursor-agent", "--yolo"] },
      environment_keys: [],
    },
  });
  api.listProfiles.mockResolvedValue({ ok: true, result: { profiles: [] } });
  let form!: ReturnType<typeof useCodexVoiceAnalystSettings>;
  const sessionController = controller();
  function Harness() {
    form = useCodexVoiceAnalystSettings(true, sessionController);
    return null;
  }
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  try {
    await act(async () => root.render(<Harness />));
    expect(form.settings.runtime_mode).toBe("acp");
    expect(form.hasChanges).toBe(false);
    await act(async () => form.setRuntime("grok"));
    expect(form.settings).toMatchObject({ runtime: "grok", command: "" });
  } finally {
    await act(async () => root.unmount());
    host.remove();
  }
});

it("keeps a Custom credential draft when choosing a Profile and returning before saving", async () => {
  api.fetchSettings.mockResolvedValue({
    ok: true,
    result: { settings: customSettings, environment_keys: [] },
  });
  api.listProfiles.mockResolvedValue({
    ok: true,
    result: {
      profiles: [
        { id: "fixture-linked", scope: "global", owner_id: "", runtime: "codex", command: [] },
      ],
    },
  });
  const sessionController = controller();
  let form!: ReturnType<typeof useCodexVoiceAnalystSettings>;
  function Harness() {
    form = useCodexVoiceAnalystSettings(true, sessionController);
    return null;
  }
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  try {
    await act(async () => root.render(<Harness />));
    await act(async () =>
      form.setEnvironmentChanges({
        setVars: { FIXTURE_KEY: "staged-only" },
        unsetKeys: [],
        clearAll: false,
      }),
    );
    await act(async () => form.changeMode("profile"));
    await act(async () => form.changeMode("custom"));
    expect(form.environmentChanges.setVars).toEqual({ FIXTURE_KEY: "staged-only" });
    expect(api.updateSettings).not.toHaveBeenCalled();
  } finally {
    await act(async () => root.unmount());
    host.remove();
  }
});

it.each(["clean", "before refresh", "during refresh"])(
  "recovers environment metadata without discarding a %s draft",
  async (when) => {
    api.fetchSettings.mockResolvedValueOnce({
      ok: false,
      error: { code: "fixture", message: "Initial settings read failed" },
    });
    api.listProfiles.mockResolvedValue({ ok: true, result: { profiles: [] } });
    let release!: (value: unknown) => void;
    api.fetchSettings.mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          release = resolve;
        }),
    );
    const sessionController = controller();
    let form!: ReturnType<typeof useCodexVoiceAnalystSettings>;
    function Harness() {
      form = useCodexVoiceAnalystSettings(true, sessionController);
      return null;
    }
    const host = document.createElement("div");
    document.body.append(host);
    const root = createRoot(host);
    const edit = () =>
      act(async () => {
        form.setCommand("keep-this-draft");
        form.setEnvironmentChanges({
          setVars: { FIXTURE_SETTING: "synthetic" },
          unsetKeys: [],
          clearAll: false,
        });
      });
    try {
      await act(async () => root.render(<Harness />));
      expect(form.settingsLoadFailed).toBe(true);
      if (when === "before refresh") await edit();
      let pending!: Promise<void>;
      await act(async () => {
        pending = form.refreshEnvironment();
      });
      if (when === "during refresh") await edit();
      await act(async () => {
        release({
          ok: true,
          result: {
            settings: { ...customSettings, command: ["saved-command"] },
            environment_keys: ["EXISTING_FIXTURE_SETTING"],
          },
        });
        await pending;
      });
      expect(form.environmentRefreshing).toBe(false);
      expect(form.settingsLoadFailed).toBe(false);
      expect(form.environmentKeys).toEqual(["EXISTING_FIXTURE_SETTING"]);
      if (when === "clean") {
        expect(form.settings.command).toBe("saved-command");
        expect(form.hasChanges).toBe(false);
      } else {
        expect(form.settings.command).toBe("keep-this-draft");
        expect(form.environmentChanges.setVars).toEqual({ FIXTURE_SETTING: "synthetic" });
        expect(form.saveDisabled).toBe(false);
        // Discard must restore the newly read baseline, rather than the failed initial read.
        await act(async () => form.discard());
        expect(form.settings.command).toBe("saved-command");
        expect(form.environmentChanges.setVars).toEqual({});
        expect(form.hasChanges).toBe(false);
      }
    } finally {
      await act(async () => root.unmount());
      host.remove();
    }
  },
);
