/**
 * Each sign-in code the daemon pauses a member for (AcpAuthenticationRequired in
 * crates/cccc-daemon/src/ops/codex_voice_analyst.rs): the `actors` key naming the pause, and
 * its English words for places that show untranslated text.
 */
const LOGIN_PAUSES = {
  antigravity_login_required: {
    key: "runtimeAntigravityLoginPaused",
    english: "Sign in to Antigravity ACP",
  },
  qoder_login_required: { key: "runtimeQoderLoginPaused", english: "Sign in to Qoder" },
  vibe_credentials_required: {
    key: "runtimeVibeCredentialsPaused",
    english: "Set up Mistral Vibe credentials",
  },
  copilot_login_required: {
    key: "runtimeCopilotLoginPaused",
    english: "Sign in to GitHub Copilot",
  },
  kimi_login_required: { key: "runtimeKimiLoginPaused", english: "Sign in to Kimi Code" },
  kiro_login_required: { key: "runtimeKiroLoginPaused", english: "Sign in to Kiro" },
  droid_login_required: { key: "runtimeDroidLoginPaused", english: "Set up Droid authentication" },
  grok_login_required: { key: "runtimeGrokLoginPaused", english: "Sign in to Grok" },
  omp_setup_required: { key: "runtimeOmpSetupPaused", english: "Set up OMP" },
  auggie_login_required: { key: "runtimeAuggieLoginPaused", english: "Sign in to Auggie" },
} as const;

export type AcpAuthenticationCode = keyof typeof LOGIN_PAUSES;

export function isAcpAuthenticationCode(code: unknown): code is AcpAuthenticationCode {
  return typeof code === "string" && Object.prototype.hasOwnProperty.call(LOGIN_PAUSES, code);
}

/** The `actors` key and English words for a sign-in pause, or null for any other reason. */
export function loginPause(code: unknown): { key: string; english: string } | null {
  return isAcpAuthenticationCode(code) ? LOGIN_PAUSES[code] : null;
}

/** Keys in `actors` for runtime startup that requires the user to intervene. */
export function runtimeConfirmationKeys(runtime?: string, pauseReason?: string | null) {
  const setup = runtime === "hermes";
  // A closed terminal does not say why it closed: a declined prompt, a lost
  // network and a crash look the same, so only a reported sign-in code is named.
  const paused =
    loginPause(pauseReason)?.key ?? (setup ? "runtimeSetupPaused" : "runtimeStartupInputPaused");
  return {
    pending: setup ? "runtimeSetupPending" : "runtimeConfirmationPending",
    hint: setup ? "runtimeSetupHint" : "runtimeConfirmationHint",
    required: setup ? "runtimeSetupRequired" : "runtimeConfirmationRequired",
    openTerminal: setup ? "runtimeSetupOpenTerminal" : "runtimeConfirmationOpenTerminal",
    paused,
    pausedHint: `${paused}Hint`,
  };
}
