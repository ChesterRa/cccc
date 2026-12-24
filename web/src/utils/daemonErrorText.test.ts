import { afterEach, beforeEach, describe, expect, it } from "vite-plus/test";
import i18n, { i18nReady } from "../i18n";
import { commandInError } from "./commandError";
import { formatDaemonError } from "./daemonErrorText";

const MAPPED_CODES = [
  "delivery_in_progress",
  "delivery_ambiguous",
  "already_delivered",
  "shutdown_in_progress",
  "runtime_shutting_down",
  "daemon_unavailable",
  "path_not_found",
  "not_dir",
  "invalid_project_root",
  "no_enabled_recipients",
  "file_too_large",
  "actor_browser_busy",
  "actor_switch_pending",
  "group_copy_invalid_package",
] as const;

const LIMIT_MAPPED_CODES = [
  { code: "avatar_too_large", maxBytes: 2 * 1024 * 1024, expectedLimit: "2 MiB" },
  { code: "branding_asset_too_large", maxBytes: 2 * 1024 * 1024, expectedLimit: "2 MiB" },
  { code: "group_copy_too_large", maxBytes: 1024 * 1024 * 1024, expectedLimit: "1 GiB" },
] as const;

describe("formatDaemonError", () => {
  beforeEach(async () => {
    await i18nReady;
    await i18n.changeLanguage("en");
  });

  afterEach(async () => {
    await i18n.changeLanguage("en");
  });

  it.each(["en", "zh", "ja"] as const)(
    "maps every actionable daemon code with original code in parentheses for %s",
    async (lang) => {
      await i18n.changeLanguage(lang);
      for (const code of MAPPED_CODES) {
        const formatted = formatDaemonError({ code, message: "raw daemon text" });
        expect(formatted).not.toContain("raw daemon text");
        expect(formatted).not.toContain("daemonErrors.");
        expect(formatted).toContain(lang === "en" ? `(${code})` : `（${code}）`);
      }
    },
  );

  it.each(["en", "zh", "ja"] as const)(
    "says which change refused a start and what to do next, for %s",
    async (lang) => {
      await i18n.changeLanguage(lang);
      const next = i18n.t("common:resumeRefused.next");
      for (const reason of [
        "resume_workspace",
        "resume_storage",
        "resume_address",
        "resume_settings",
        "resume_model_unconfirmed",
      ]) {
        const formatted = formatDaemonError({
          code: "resume_settings_changed",
          message: "raw daemon text",
          details: { reason },
        });
        expect(formatted.startsWith(i18n.t(`common:resumeRefused.reasons.${reason}`))).toBe(true);
        expect(formatted.endsWith(next)).toBe(true);
        expect(formatted).not.toContain("resumeRefused.");
      }
      // Found only at launch, after the running member stopped: say so first.
      const stopped = formatDaemonError({
        code: "resume_settings_changed",
        message: "raw daemon text",
        details: { reason: "resume_settings", previous_runtime_stopped: true },
      });
      expect(stopped.startsWith(i18n.t("common:resumeRefused.stopped"))).toBe(true);
      expect(stopped).toContain(i18n.t("common:resumeRefused.reasons.resume_settings"));
      expect(stopped.endsWith(next)).toBe(true);
      // A reason this build does not know keeps the daemon's own text.
      expect(
        formatDaemonError({
          code: "resume_settings_changed",
          message: "raw daemon text",
          details: { reason: "resume_elsewhere" },
        }),
      ).toBe("resume_settings_changed: raw daemon text");
    },
  );

  it("names the member whose Kilo command stopped a Group start", async () => {
    await i18n.changeLanguage("zh");
    const hint = i18n.t("actors:kiloManagedModelHint");
    expect(
      formatDaemonError({
        code: "kilo_terminal_options",
        message: "model: Remove --model, -m and --agent from the Kilo member's launch command.",
        details: { actor_id: "model" },
      }),
    ).toBe(`model: ${hint}`);
    expect(formatDaemonError({ code: "kilo_terminal_options", message: "raw" })).toBe(hint);
  });

  it("reuses shutdown guidance for runtime_shutting_down while preserving its own code", async () => {
    await i18n.changeLanguage("zh");
    const shutdownText = formatDaemonError({ code: "shutdown_in_progress", message: "raw" });
    const runtimeText = formatDaemonError({ code: "runtime_shutting_down", message: "raw" });
    expect(runtimeText).toBe(shutdownText.replace("shutdown_in_progress", "runtime_shutting_down"));
  });

  it("keeps Antigravity's login code in front of its guidance, for the copy key", async () => {
    await i18n.changeLanguage("zh");
    const guidance =
      "Sign in to Antigravity on the CCCC host with `cccc setup --runtime antigravity --runtime-mode acp --login`, then start it again.";
    expect(formatDaemonError({ code: "antigravity_login_required", message: guidance })).toBe(
      `antigravity_login_required: ${guidance}`,
    );
  });

  it.each([
    ["antigravity_login_required", "cccc setup --runtime antigravity --runtime-mode acp --login"],
    ["copilot_login_required", "copilot login"],
    ["kimi_login_required", "kimi login"],
    ["kiro_login_required", "kiro-cli login"],
    ["grok_login_required", "grok login"],
    ["auggie_login_required", "auggie auth login"],
    ["droid_login_required", null],
    ["qoder_login_required", null],
    ["vibe_credentials_required", null],
    ["omp_setup_required", null],
  ] as const)("gives %s a copy key only when one command signs it in", async (code, command) => {
    await i18n.changeLanguage("ja");
    const text = formatDaemonError({ code, message: "Sign in on the CCCC host." });
    expect(commandInError(text)?.command ?? null).toBe(command);
    // The others are localized here instead, with no provider words.
    if (command === null) expect(text).not.toContain("Sign in on the CCCC host.");
  });

  it.each(["en", "zh", "ja"] as const)(
    "guides Qoder sign-in without provider diagnostics in %s",
    async (lang) => {
      await i18n.changeLanguage(lang);
      const text = formatDaemonError({
        code: "qoder_login_required",
        message: "raw authorization error",
      });
      expect(text).toContain("qoder login");
      expect(text).not.toContain("raw authorization error");
      expect(text).not.toContain("qoder_login_required");
      expect(text).not.toContain("vibe-acp");
      const vibe = formatDaemonError({
        code: "vibe_credentials_required",
        message: "raw credentials error",
      });
      expect(vibe).toContain("vibe-acp --setup");
      expect(vibe).not.toContain("qoder login");
      expect(vibe).not.toContain("raw credentials error");
      expect(vibe).not.toContain("vibe_credentials_required");
    },
  );

  it.each(["en", "zh", "ja"] as const)(
    "formats upload too-large guidance from details.max_bytes for %s",
    async (lang) => {
      await i18n.changeLanguage(lang);
      for (const { code, maxBytes, expectedLimit } of LIMIT_MAPPED_CODES) {
        const formatted = formatDaemonError({
          code,
          message: "raw daemon text",
          details: { max_bytes: maxBytes },
        });
        expect(formatted).not.toContain("raw daemon text");
        expect(formatted).not.toContain("{{limit}}");
        expect(formatted).toContain(expectedLimit);
        expect(formatted).toContain(lang === "en" ? `(${code})` : `（${code}）`);
      }
    },
  );

  it("falls back to raw diagnostic when max_bytes is missing or invalid", async () => {
    await i18n.changeLanguage("zh");
    for (const { code } of LIMIT_MAPPED_CODES) {
      expect(formatDaemonError({ code, message: "raw limit text" })).toBe(
        `${code}: raw limit text`,
      );
      expect(
        formatDaemonError({ code, message: "raw limit text", details: { max_bytes: 0 } }),
      ).toBe(`${code}: raw limit text`);
      expect(
        formatDaemonError({ code, message: "raw limit text", details: { max_bytes: "2 MiB" } }),
      ).toBe(`${code}: raw limit text`);
    }
  });

  it.each(["en", "zh", "ja"] as const)(
    "names the accepted image types from details.accepted for %s",
    async (lang) => {
      await i18n.changeLanguage(lang);
      for (const code of ["branding_asset_unsupported_type", "avatar_unsupported_type"] as const) {
        const formatted = formatDaemonError({
          code,
          message: "unsupported asset type: text/plain",
          details: { accepted: ["PNG", "JPEG", "WebP"] },
        });
        expect(formatted).not.toContain("text/plain");
        expect(formatted).not.toContain("{{types}}");
        expect(formatted).toContain("PNG, JPEG, WebP");
        expect(formatted).toContain(lang === "en" ? `(${code})` : `（${code}）`);
      }
    },
  );

  it("falls back to the raw message when the accepted types are missing", async () => {
    await i18n.changeLanguage("zh");
    for (const code of ["branding_asset_unsupported_type", "avatar_unsupported_type"] as const) {
      expect(formatDaemonError({ code, message: "raw type text" }, "failed")).toBe("raw type text");
      expect(formatDaemonError({ code, message: "raw type text", details: { accepted: [] } })).toBe(
        `${code}: raw type text`,
      );
    }
  });

  it("preserves raw message or fallback for unmapped errors when a fallback is supplied", async () => {
    await i18n.changeLanguage("zh");
    expect(
      formatDaemonError({ code: "invalid_request", message: "unsupported favicon type" }, "failed"),
    ).toBe("unsupported favicon type");
    expect(formatDaemonError({ code: "invalid_request", message: "" }, "failed")).toBe("failed");
    expect(formatDaemonError(undefined, "failed")).toBe("failed");
    expect(
      formatDaemonError(
        {
          code: "avatar_too_large",
          message: "avatar file exceeds 2 MiB",
          details: { max_bytes: 2 * 1024 * 1024 },
        },
        "failed",
      ),
    ).toContain("（avatar_too_large）");
    expect(
      formatDaemonError(
        { code: "avatar_too_large", message: "avatar file exceeds 2 MiB" },
        "failed",
      ),
    ).toBe("avatar file exceeds 2 MiB");
  });

  it("keeps raw code and message for unmapped and diagnostic errors and handles partial shapes", () => {
    for (const code of [
      "actor_not_found",
      "invalid_args",
      "invalid_path",
      "setup_required",
      "runtime_error",
      "runtime_mcp_setup_failed",
    ]) {
      expect(formatDaemonError({ code, message: "Detailed diagnostic text" })).toBe(
        `${code}: Detailed diagnostic text`,
      );
    }
    expect(formatDaemonError({ code: "actor_not_found", message: "" })).toBe("actor_not_found");
    expect(formatDaemonError({ code: "", message: "Network failed" })).toBe("Network failed");
    expect(formatDaemonError(null)).toBe("");
    expect(formatDaemonError(undefined)).toBe("");
  });
});
