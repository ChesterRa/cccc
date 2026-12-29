import { describe, expect, it } from "vite-plus/test";

import chatEn from "../i18n/locales/en/chat.json";
import { deliveryReasonText } from "./deliveryReasonText";

const t = (key: string, options?: Record<string, unknown>) =>
  options ? `${key} ${JSON.stringify(options)}` : key;

describe("deliveryReasonText", () => {
  it("gives every daemon delivery code its own copy", () => {
    const codes = [
      "missing_project_root",
      "scope_not_attached",
      "runtime_confirmation_paused",
      "antigravity_login_required",
      "qoder_login_required",
      "vibe_credentials_required",
      "copilot_login_required",
      "kimi_login_required",
      "kiro_login_required",
      "droid_login_required",
      "grok_login_required",
      "auggie_login_required",
      "omp_setup_required",
      "resume_paused",
      "credential_rejected",
      "credential_unavailable",
      "context_window_exceeded",
      "agent_not_running",
      "claude_model_flag",
      "command_limit_unsupported",
      "pi_prompt_rejected",
      "native_receiver_unavailable",
      "daemon_restarted_unconfirmed",
      "native_receiver_unconfirmed",
    ];
    for (const code of codes) {
      expect(deliveryReasonText(t, code, "failed")).toBe(`chat:deliveryReasons.${code}`);
      expect(chatEn.deliveryReasons).toHaveProperty(code);
    }
  });

  it("says which change held a message and what to do next", () => {
    expect(deliveryReasonText(t, "resume_address", "failed")).toBe(
      "common:resumeRefused.reasons.resume_address common:resumeRefused.next",
    );
    expect(deliveryReasonText(t, "resume_elsewhere", "failed")).toBe("");
  });

  it("reuses daemon error copy and Chet's own notice", () => {
    expect(deliveryReasonText(t, "invalid_project_root", "failed")).toBe(
      'common:daemonErrors.invalid_project_root {"code":"invalid_project_root"}',
    );
    expect(deliveryReasonText(t, "chet_wait_expired", "failed")).toBe("chat:chetRequestNotSent");
    expect(deliveryReasonText(t, "kilo_terminal_options", "failed")).toBe(
      "actors:kiloManagedModelHint",
    );
  });

  it("never reads a cause from free text and keeps the check before a resend", () => {
    expect(deliveryReasonText(t, undefined, "failed")).toBe("");
    expect(deliveryReasonText(t, "a_code_from_a_newer_daemon", "failed")).toBe("");
    expect(deliveryReasonText(t, "", "ambiguous")).toBe("chat:deliveryReasons.unknownAmbiguous");
    expect(deliveryReasonText(t, " ", "ambiguous")).toBe("chat:deliveryReasons.unknownAmbiguous");
  });
});
