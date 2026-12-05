export type AcpAuthenticationCode =
  | "antigravity_login_required"
  | "qoder_login_required"
  | "vibe_credentials_required";

export function isAcpAuthenticationCode(code: unknown): code is AcpAuthenticationCode {
  return (
    code === "antigravity_login_required" ||
    code === "qoder_login_required" ||
    code === "vibe_credentials_required"
  );
}

/** Keys in `actors` for runtime startup that requires the user to intervene. */
export function runtimeConfirmationKeys(runtime?: string, pauseReason?: string | null) {
  const setup = runtime === "hermes";
  const claude = runtime === "claude";
  const paused =
    pauseReason === "antigravity_login_required"
      ? "runtimeAntigravityLoginPaused"
      : pauseReason === "qoder_login_required"
        ? "runtimeQoderLoginPaused"
        : pauseReason === "vibe_credentials_required"
          ? "runtimeVibeCredentialsPaused"
          : setup
            ? "runtimeSetupPaused"
            : claude
              ? "runtimeConfirmationPaused"
              : "runtimeStartupInputPaused";
  return {
    pending: setup ? "runtimeSetupPending" : "runtimeConfirmationPending",
    hint: setup ? "runtimeSetupHint" : "runtimeConfirmationHint",
    required: setup ? "runtimeSetupRequired" : "runtimeConfirmationRequired",
    openTerminal: setup ? "runtimeSetupOpenTerminal" : "runtimeConfirmationOpenTerminal",
    paused,
    pausedHint: `${paused}Hint`,
  };
}
