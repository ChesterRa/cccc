import { describe, expect, it } from "vite-plus/test";
import en from "../../i18n/locales/en/modals.json";
import ja from "../../i18n/locales/ja/modals.json";
import zh from "../../i18n/locales/zh/modals.json";
import { HERMES_START_PROBLEM_CODES } from "../../services/api/chet";
import { codexVoiceSettingsErrorText } from "../codexVoice/codexVoiceControllerText";
import { chetHermesFailureText } from "./chetHermesProblemText";
import { chetWarningNeedsUser } from "./chetWarnings";

type Locale = typeof en;

function translator(locale: Locale) {
  return (key: string, options?: Record<string, unknown>) => {
    const path = key.replace(/^modals:/, "").split(".");
    let value: unknown = locale;
    for (const part of path) value = (value as Record<string, unknown> | undefined)?.[part];
    if (typeof value !== "string") throw new Error(`missing ${key}`);
    return value.replace(/\{\{(\w+)\}\}/g, (_, name: string) => String(options?.[name] ?? ""));
  };
}

describe("Chet's Hermes failures", () => {
  it.each([
    ["en", en],
    ["zh", zh],
    ["ja", ja],
  ] as const)("names every Hermes case and what runs now in %s", (_language, locale) => {
    const t = translator(locale);
    for (const code of HERMES_START_PROBLEM_CODES) {
      const problem = t(`chet.hermes.${code}`);
      expect(chetHermesFailureText(t, code, {})).toBe(problem);
      expect(chetHermesFailureText(t, code, { previous_runtime_status: "none" })).toBe(problem);
      for (const status of ["unchanged", "restored", "stopped"] as const) {
        const previous = t(`chet.previousRuntime.${status}`);
        expect(chetHermesFailureText(t, code, { previous_runtime_status: status })).toBe(
          `${previous}\n${problem}`,
        );
      }
    }
  });

  it("points a conflict to a separate Hermes profile, never to deleting the entry", () => {
    for (const locale of [en, zh, ja]) {
      const text = translator(locale)("chet.hermes.hermes_mcp_entry_conflict");
      expect(text).toContain("hermes profile create cccc-chet --no-alias");
      expect(text).toContain("hermes --profile cccc-chet --tui");
      expect(text).not.toContain("--yolo");
    }
  });

  it("uses the Hermes words for a failed save before any generic text", () => {
    const t = translator(zh);
    expect(
      codexVoiceSettingsErrorText(t, "hermes_mcp_entry_conflict", "raw", {
        previous_runtime_status: "unchanged",
      }),
    ).toBe(`${t("chet.previousRuntime.unchanged")}\n${t("chet.hermes.hermes_mcp_entry_conflict")}`);
  });
});

describe("Chet warnings", () => {
  it("does not ask for the user over a new session the user already confirmed", () => {
    expect(chetWarningNeedsUser("analyst_configuration_started_new_session")).toBe(false);
    expect(chetWarningNeedsUser("")).toBe(false);
    expect(chetWarningNeedsUser(null)).toBe(false);
    expect(chetWarningNeedsUser("analyst_workspace_migrated")).toBe(true);
    expect(chetWarningNeedsUser("analyst_context_lost")).toBe(true);
  });
});
