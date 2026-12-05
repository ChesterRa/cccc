import { describe, expect, it } from "vite-plus/test";
import type { CodexVoiceReadiness } from "../../services/api";
import en from "../../i18n/locales/en/modals.json";
import zh from "../../i18n/locales/zh/modals.json";
import ja from "../../i18n/locales/ja/modals.json";
import { codexVoiceReadinessProblem } from "./codexVoiceControllerText";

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
      const text = codexVoiceReadinessProblem(t, { ...ready, analyst_runtime_available: false });
      expect(text).toBe(t("codexVoiceAnalystRuntimeMissing", { runtime: "antigravity" }));
      expect(text).toContain("antigravity");
    },
  );

  it("names a retired Chet runtime before any detection result", () => {
    const t = (key: string) => key;
    expect(
      codexVoiceReadinessProblem(t, {
        ...ready,
        analyst_runtime: "cursor",
        analyst_runtime_available: true,
        runtime_retired: true,
      }),
    ).toBe("common:daemonErrors.runtime_retired");
  });

  it("preserves native runtime diagnostics and credential precedence", () => {
    const t = (key: string, options?: Record<string, unknown>) =>
      `${key}:${String(options?.runtime ?? "")}`;
    expect(
      codexVoiceReadinessProblem(t, {
        ...ready,
        analyst_runtime: "opencode",
        analyst_runtime_available: false,
        realtime_credentials_available: false,
      }),
    ).toBe("codexVoiceAnalystRuntimeMissing:opencode");
    expect(codexVoiceReadinessProblem(t, { ...ready, realtime_credentials_available: false })).toBe(
      "codexVoiceCodexLoginRequired:",
    );
    expect(codexVoiceReadinessProblem(t, ready)).toBe("");
    expect(codexVoiceReadinessProblem(t, null)).toBe("");
  });
});
