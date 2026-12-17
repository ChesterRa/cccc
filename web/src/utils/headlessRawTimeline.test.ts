import { expect, it } from "vite-plus/test";
import { buildHeadlessRawTraceEntries } from "./headlessRawTimeline";

it("shows completed tool calls as ended without claiming success", () => {
  const entries = buildHeadlessRawTraceEntries([
    {
      id: "started",
      type: "headless.activity.started",
      data: { activity_id: "working", kind: "tool", status: "started", summary: "bash" },
    },
    {
      id: "failed-started",
      type: "headless.activity.started",
      data: { activity_id: "failed", kind: "tool", status: "started", summary: "bash" },
    },
    {
      id: "failed",
      type: "headless.activity.completed",
      data: {
        activity_id: "failed",
        kind: "tool",
        status: "completed",
        summary: "bash failed",
        command: "cargo test",
        tool_name: "bash",
      },
    },
    {
      id: "succeeded",
      type: "headless.activity.completed",
      data: { activity_id: "succeeded", kind: "tool", status: "completed", summary: "bash" },
    },
    { id: "turn", type: "headless.turn.completed", data: { turn_id: "turn-1" } },
  ]);

  expect(entries).toHaveLength(4);
  expect(entries[0]).toMatchObject({ tone: "info", live: true });
  expect(entries[1]).toMatchObject({
    title: "cargo test",
    detailLines: ["bash failed", "tool: bash"],
    tone: "neutral",
    live: false,
  });
  expect(entries[2]).toMatchObject({ tone: "neutral", live: false });
  expect(entries[3]).toMatchObject({ tone: "success", live: false });
});

it("names a session exit by its reason", () => {
  const entries = buildHeadlessRawTraceEntries([
    { id: "qoder", type: "headless.session.exited", data: { reason: "qoder_login_required" } },
    { id: "vibe", type: "headless.session.exited", data: { reason: "vibe_credentials_required" } },
    {
      id: "prompt",
      type: "headless.session.exited",
      data: { reason: "interactive_confirmation_ended" },
    },
    { id: "other", type: "headless.session.exited", data: { reason: "something_new" } },
    { id: "bare", type: "headless.session.exited", data: {} },
    {
      id: "antigravity",
      type: "headless.session.exited",
      data: { reason: "antigravity_login_required" },
    },
    { id: "copilot", type: "headless.session.exited", data: { reason: "copilot_login_required" } },
    { id: "kimi", type: "headless.session.exited", data: { reason: "kimi_login_required" } },
    { id: "kiro", type: "headless.session.exited", data: { reason: "kiro_login_required" } },
    { id: "droid", type: "headless.session.exited", data: { reason: "droid_login_required" } },
    { id: "grok", type: "headless.session.exited", data: { reason: "grok_login_required" } },
    { id: "auggie", type: "headless.session.exited", data: { reason: "auggie_login_required" } },
  ]);
  expect(entries.map((entry) => entry.kind === "event" && entry.titleKey)).toEqual([
    "runtimeQoderLoginPaused",
    "runtimeVibeCredentialsPaused",
    "runtimeStartupInputPaused",
    "headlessRawSessionExited",
    "headlessRawSessionExited",
    "runtimeAntigravityLoginPaused",
    "runtimeCopilotLoginPaused",
    "runtimeKimiLoginPaused",
    "runtimeKiroLoginPaused",
    "runtimeDroidLoginPaused",
    "runtimeGrokLoginPaused",
    "runtimeAuggieLoginPaused",
  ]);
  expect(entries.slice(6).map((entry) => entry.kind === "event" && entry.title)).toEqual([
    "Sign in to GitHub Copilot",
    "Sign in to Kimi Code",
    "Sign in to Kiro",
    "Set up Droid authentication",
    "Sign in to Grok",
    "Sign in to Auggie",
  ]);
  expect(entries[0]).toMatchObject({
    badge: "STATE",
    title: "Sign in to Qoder",
    tone: "warning",
    detailLines: ["reason: qoder_login_required"],
  });
  expect(entries[3]).toMatchObject({ tone: "neutral", detailLines: ["reason: something_new"] });
  expect(entries[4]).toMatchObject({ title: "Session exited", detailLines: [] });
  expect(entries[5]).toMatchObject({ title: "Sign in to Antigravity ACP", tone: "warning" });
});
