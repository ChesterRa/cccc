import { describe, expect, it } from "vite-plus/test";
import type { CodexVoiceReadiness } from "../../services/api";
import en from "../../i18n/locales/en/modals.json";
import zh from "../../i18n/locales/zh/modals.json";
import ja from "../../i18n/locales/ja/modals.json";
import {
  codexVoiceAnalystReadinessProblem,
  codexVoiceCallReadinessProblem,
  codexVoiceCallStatus,
} from "./codexVoiceControllerText";

const ready: CodexVoiceReadiness = {
  supported_modes: ["assistant", "persona"],
  analyst_runtime: "antigravity",
  analyst_runtime_available: true,
  realtime_credentials_available: true,
};

describe("Voice readiness diagnostics", () => {
  it.each([en, zh, ja])(
    "names a missing Antigravity CLI like any other missing runtime in each supported language",
    (locale) => {
      const t = (key: string, options?: Record<string, unknown>) =>
        (locale[key as keyof typeof locale] as string).replace(
          "{{runtime}}",
          String(options?.runtime),
        );
      const text = codexVoiceAnalystReadinessProblem(t, {
        ...ready,
        analyst_runtime_available: false,
      });
      expect(text).toBe(t("codexVoiceAnalystRuntimeMissing", { runtime: "Antigravity CLI" }));
      expect(text).toContain("Antigravity CLI");
    },
  );

  it("names a retired Chet runtime before any detection result", () => {
    const t = (key: string) => key;
    expect(
      codexVoiceAnalystReadinessProblem(t, {
        ...ready,
        analyst_runtime: "cursor",
        analyst_runtime_available: true,
        runtime_retired: true,
      }),
    ).toBe("common:daemonErrors.runtime_retired");
  });

  it("keeps Chet's runtime and the voice login as separate problems", () => {
    const t = (key: string, options?: Record<string, unknown>) =>
      `${key}:${String(options?.runtime ?? "")}`;
    const both = {
      ...ready,
      analyst_runtime: "opencode",
      analyst_runtime_available: false,
      realtime_credentials_available: false,
    };
    expect(codexVoiceAnalystReadinessProblem(t, both)).toBe(
      "codexVoiceAnalystRuntimeMissing:OpenCode",
    );
    expect(codexVoiceCallReadinessProblem(t, both)).toBe("codexVoiceCodexLoginRequired:");
    // A missing Chet runtime alone does not stop a call.
    expect(codexVoiceCallReadinessProblem(t, { ...ready, analyst_runtime_available: false })).toBe(
      "",
    );
    expect(codexVoiceCallReadinessProblem(t, ready)).toBe("");
    expect(codexVoiceCallReadinessProblem(t, null)).toBe("");
    expect(codexVoiceAnalystReadinessProblem(t, null)).toBe("");
  });

  it("blocks starting only on the voice connection, whoever the call starts with", () => {
    const status = (readiness: CodexVoiceReadiness) =>
      codexVoiceCallStatus({
        externalCall: false,
        checking: false,
        isEngaged: false,
        readiness,
        phase: "idle",
        error: "",
        refreshError: "",
      } as never).blocked;
    expect(status({ ...ready, analyst_runtime_available: false })).toBe(false);
    expect(status({ ...ready, runtime_retired: true })).toBe(false);
    expect(status({ ...ready, realtime_credentials_available: false })).toBe(true);
    expect(
      status({ ...ready, realtime_unavailable_reason: "grok_voice_build_login_unsupported" }),
    ).toBe(true);
  });

  it("says the microphone is off instead of listening, and keeps the voice's own phases", () => {
    const label = (phase: "listening" | "speaking" | "connecting", microphoneMuted: boolean) =>
      codexVoiceCallStatus({
        externalCall: false,
        checking: false,
        isEngaged: true,
        readiness: ready,
        phase,
        error: "",
        refreshError: "",
        microphoneMuted,
      }).labelKey;
    expect(label("listening", true)).toBe("codexVoiceMicrophoneMuted");
    expect(label("listening", false)).toBe("codexVoicePhase.listening");
    expect(label("speaking", true)).toBe("codexVoicePhase.speaking");
    expect(label("connecting", true)).toBe("codexVoicePhase.connecting");
    // A call held by another page names that first; its microphone is not this page's.
    expect(
      codexVoiceCallStatus({
        externalCall: true,
        checking: false,
        isEngaged: true,
        readiness: ready,
        phase: "listening",
        error: "",
        refreshError: "",
        microphoneMuted: true,
      }).labelKey,
    ).toBe("codexVoiceActiveElsewhere");
    for (const locale of [en, zh, ja]) expect(locale.codexVoiceMicrophoneMuted).toBeTruthy();
  });

  it.each([en, zh, ja])(
    "names a provider the host cannot use instead of asking for a login it would not accept",
    (locale) => {
      const errors = locale.codexVoiceErrors as Record<string, string>;
      const t = (key: string) =>
        key.startsWith("codexVoiceErrors.")
          ? errors[key.slice("codexVoiceErrors.".length)]
          : (locale[key as keyof typeof locale] as string);
      const grok: CodexVoiceReadiness = {
        ...ready,
        realtime_provider: "grok",
        realtime_runtime_available: true,
        realtime_credentials_available: false,
      };
      expect(codexVoiceCallReadinessProblem(t, grok)).toBe(t("codexVoiceGrokLoginRequired"));
      const text = codexVoiceCallReadinessProblem(t, {
        ...grok,
        realtime_unavailable_reason: "grok_voice_build_login_unsupported",
      });
      expect(text).toBe(errors.grok_voice_build_login_unsupported);
      expect(text).toContain("Grok Build 2.0");
      // Chet's runtime does not change what a call reports first.
      expect(
        codexVoiceCallReadinessProblem(t, {
          ...grok,
          analyst_runtime_available: false,
          realtime_unavailable_reason: "grok_voice_build_login_unsupported",
        }),
      ).toBe(errors.grok_voice_build_login_unsupported);
    },
  );
});
