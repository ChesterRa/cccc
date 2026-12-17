import { expect, it } from "vite-plus/test";
import en from "../i18n/locales/en/actors.json";
import { loginPause, runtimeConfirmationKeys } from "./runtimeConfirmationKeys";

it("names Hermes's first setup apart from Claude's confirmation and the startup wait", () => {
  const hermes = runtimeConfirmationKeys("hermes");
  const claude = runtimeConfirmationKeys("claude");
  // A failed launch can roll back the stored runtime even when its current Profile needs Qoder sign-in.
  const qoder = runtimeConfirmationKeys("claude", "qoder_login_required");
  const vibe = runtimeConfirmationKeys("qoder", "vibe_credentials_required");
  const antigravity = runtimeConfirmationKeys("antigravity", "antigravity_login_required");
  const other = runtimeConfirmationKeys("kiro");
  // These keys are built at run time, so the literal key scan cannot see them.
  for (const keys of [hermes, claude, qoder, vibe, antigravity, other])
    for (const key of Object.values(keys)) expect(en).toHaveProperty([key]);
  expect(hermes).toMatchObject({ pending: "runtimeSetupPending", paused: "runtimeSetupPaused" });
  expect(claude).toMatchObject({
    pending: "runtimeConfirmationPending",
    paused: "runtimeConfirmationPaused",
  });
  // Only Claude and Hermes wait for a confirmation terminal; others pause at startup input.
  expect(other.paused).toBe("runtimeStartupInputPaused");
  expect(other.pausedHint).toBe("runtimeStartupInputPausedHint");
  expect(qoder).toMatchObject({
    paused: "runtimeQoderLoginPaused",
    pausedHint: "runtimeQoderLoginPausedHint",
  });
  expect(vibe).toMatchObject({
    paused: "runtimeVibeCredentialsPaused",
    pausedHint: "runtimeVibeCredentialsPausedHint",
  });
  expect(antigravity).toMatchObject({
    paused: "runtimeAntigravityLoginPaused",
    pausedHint: "runtimeAntigravityLoginPausedHint",
  });
});

it.each([
  ["copilot", "copilot_login_required", "runtimeCopilotLoginPaused"],
  ["kimi", "kimi_login_required", "runtimeKimiLoginPaused"],
  ["kiro", "kiro_login_required", "runtimeKiroLoginPaused"],
  ["droid", "droid_login_required", "runtimeDroidLoginPaused"],
  ["grok", "grok_login_required", "runtimeGrokLoginPaused"],
  ["auggie", "auggie_login_required", "runtimeAuggieLoginPaused"],
])("names the %s sign-in pause by its code", (runtime, code, paused) => {
  const keys = runtimeConfirmationKeys(runtime, code);
  expect(keys).toMatchObject({ paused, pausedHint: `${paused}Hint` });
  for (const key of Object.values(keys)) expect(en).toHaveProperty([key]);
});

it("treats only the daemon's sign-in codes as sign-in pauses", () => {
  expect(loginPause("grok_login_required")).toEqual({
    key: "runtimeGrokLoginPaused",
    english: "Sign in to Grok",
  });
  for (const reason of ["toString", "constructor", "devin_login_required", "", null, undefined])
    expect(loginPause(reason)).toBeNull();
  expect(runtimeConfirmationKeys("grok", "toString").paused).toBe("runtimeStartupInputPaused");
});
