// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";
import type { Actor, GroupDoc } from "../types";

const mocks = vi.hoisted(() => ({
  pause: vi.fn(),
  launch: vi.fn(),
  relaunch: vi.fn(),
  edit: vi.fn(),
  browser: vi.fn(),
  settings: vi.fn(),
  load: vi.fn(),
  recovery: vi.fn(),
  update: vi.fn(),
  release: vi.fn(),
  tail: vi.fn(),
  refresh: vi.fn(),
  error: vi.fn(),
  access: true,
  settingsOpen: false,
  connectionFailed: false,
  attachErrorCode: "",
  // A cached Group's member counts as running until its list answers.
  assumeRunning: false,
  groupDoc: null as GroupDoc | null,
}));
vi.mock("react-i18next", () => ({
  useTranslation: () => ({ t: (key: string) => key, i18n: { language: "en" } }),
}));
vi.mock("@xterm/xterm", () => ({
  Terminal: class {
    constructor() {
      throw new Error("Dots must not create a native terminal");
    }
  },
}));
vi.mock("@xterm/addon-fit", () => ({ FitAddon: class {} }));
vi.mock("../stores", () => ({
  useGroupStore: (select: (state: unknown) => unknown) =>
    select({ chatByGroup: {}, groupDoc: mocks.groupDoc, refreshActors: mocks.refresh }),
  useUIStore: (select: (state: unknown) => unknown) =>
    select({
      actorBusy: {},
      canAccessGlobalSettings: mocks.access,
      isWebAdmin: mocks.access,
      webReadOnly: false,
      showError: mocks.error,
    }),
  useObservabilityStore: (select: (state: unknown) => unknown) =>
    select({ loaded: true, terminalScrollbackLines: 1000 }),
  useTerminalSignalsStore: (select: (state: unknown) => unknown) => select({}),
  useModalStore: (select: (state: unknown) => unknown) =>
    select({
      openActorEditor: mocks.edit,
      openSettingsTarget: mocks.settings,
      modals: { settings: mocks.settingsOpen },
    }),
}));
vi.mock("../hooks/useActorDisplayState", () => ({
  useActorDisplayState: ({ actor }: { actor: Actor }) => ({
    isRunning: actor.running || mocks.assumeRunning,
    workingState: actor.effective_working_state,
  }),
}));
vi.mock("./agentTerminal/useAgentTerminalConnection", () => ({
  useAgentTerminalConnection: () => ({
    connectionStatus: "disconnected",
    attachErrorCode: mocks.attachErrorCode,
    connectionFailed: mocks.connectionFailed,
    terminalReady: false,
    terminalWritable: false,
    canSendInput: () => false,
  }),
}));
vi.mock("./webModel/WebModelRuntimePanel", () => ({ WebModelRuntimePanel: mocks.browser }));
vi.mock("./headless/ActorAcpControls", () => ({ ActorAcpControls: () => null }));
vi.mock("../services/api/localSessions", () => ({
  fetchLocalSessionRecovery: (...args: unknown[]) => mocks.recovery(...args),
}));
vi.mock("../services/api", () => ({
  fetchWebModelConnectors: async () => ({
    ok: true,
    result: {
      connectors: [{ connector_id: "shared", provider: "chatgpt_web" }],
      connector_base_url: "https://cccc.example.test",
    },
  }),
  fetchGrokActorState: (...args: unknown[]) => mocks.load(...args),
  fetchDotsActorState: (...args: unknown[]) => mocks.load(...args),
  updateDotsActorConnection: (...args: unknown[]) => mocks.update(...args),
  releaseActorStartupInput: (...args: unknown[]) => mocks.release(...args),
}));
vi.mock("../services/api/diagnostics", () => ({
  fetchTerminalTail: (...args: unknown[]) => mocks.tail(...args),
}));
import { AgentTab } from "./AgentTab";
import { STARTUP_INPUT_WAIT_SHOWN_AFTER_MS } from "../hooks/useStartupInputWaiting";

let host: HTMLDivElement;
let root: ReturnType<typeof createRoot>;
const actor = {
  id: "dot",
  runtime: "chatgpt_dots",
  enabled: true,
  running: false,
  runner_effective: "headless",
  runtime_state_source: "terminal",
  effective_working_state: "stopped",
} as Actor;
const dotsState = (patch = {}) => ({
  ok: true,
  result: {
    group_id: "g_dot",
    actor_id: "dot",
    enabled: true,
    connected: false,
    subscribed: false,
    phase: "unconfigured",
    pending_count: 0,
    ...patch,
  },
});
beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  vi.clearAllMocks();
  mocks.access = true;
  mocks.settingsOpen = false;
  mocks.connectionFailed = false;
  mocks.attachErrorCode = "";
  mocks.assumeRunning = false;
  mocks.groupDoc = { group_id: "g_dot", state: "active" };
  vi.useFakeTimers();
  mocks.load.mockResolvedValue(dotsState());
  mocks.tail.mockResolvedValue({ ok: false });
  mocks.recovery.mockImplementation(async (groupId: string, actorId: string) => ({
    ok: true,
    result: {
      group_id: groupId,
      actor_id: actorId,
      source_id: "codex:fixture",
      recovery: {
        state: "connected",
        cwd: "/synthetic/native",
        command: "CCCC_HOME='/synthetic/cccc' codex resume 'fixture'",
      },
    },
  }));
  mocks.update.mockResolvedValue({ ok: true, result: { instructions: "native setup only" } });
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
});
afterEach(async () => {
  await act(async () => root.unmount());
  host.remove();
  vi.useRealTimers();
});
async function render(
  compact: boolean,
  currentActor = actor,
  groupId = "g_dot",
  readOnly = false,
  isVisible = true,
) {
  await act(async () =>
    root.render(
      <AgentTab
        actor={currentActor}
        groupId={groupId}
        agentState={null}
        isVisible={isVisible}
        density={compact ? "compact" : "full"}
        readOnly={readOnly}
        actorStatusProvisional={false}
        onQuit={mocks.pause}
        onLaunch={mocks.launch}
        onRelaunch={mocks.relaunch}
        onNewSession={vi.fn()}
        onEdit={mocks.edit}
        onRemove={vi.fn()}
        onInbox={vi.fn()}
        busy=""
        isDark={false}
        isSmallScreen={false}
      />,
    ),
  );
}

it("describes the process running now when another runtime is saved for the next start", async () => {
  // Saved as Web Model without a restart: Claude Code still runs and still receives.
  const live: Actor = {
    id: "claude",
    title: "Claude",
    runtime: "web_model",
    effective_runtime: "claude",
    runner_effective: "pty",
    enabled: true,
    running: true,
    runtime_state_source: "managed_session",
  };
  const confirm = vi.fn(() => false);
  vi.stubGlobal("confirm", confirm);
  mocks.relaunch.mockClear();
  await render(false, live, "g_next_start");
  const key = (label: string) =>
    host.querySelector<HTMLButtonElement>(`button[aria-label="${label}"]`);
  // It is a running process: Quit, not the Web Model access pause.
  expect(key("quitAgent")).not.toBeNull();
  expect(key("dotsPause")).toBeNull();
  expect(host.textContent).toContain("Claude Code");
  expect(host.textContent).not.toContain("webAccessEnabled");
  // Restart would stop it and start what is saved, so the key says so and asks first.
  expect(key("relaunchAgent")).toBeNull();
  const restart = key("relaunchAs")!;
  expect(restart.textContent).toBe("relaunchAs");
  await act(async () => restart.click());
  expect(confirm).toHaveBeenCalledExactlyOnceWith("relaunchAsConfirm");
  expect(mocks.relaunch).not.toHaveBeenCalled();
  confirm.mockReturnValue(true);
  await act(async () => restart.click());
  expect(mocks.relaunch).toHaveBeenCalledOnce();

  // New session starts the saved runtime too: its one question names it.
  confirm.mockClear();
  await render(false, { ...live, runtime: "codex" }, "g_next_start");
  await act(async () => key("newSessionAgent")!.click());
  expect(confirm).toHaveBeenCalledExactlyOnceWith("newSessionAsConfirm");
  await render(false, { ...live, runtime: "claude" }, "g_next_start");
  await act(async () => key("newSessionAgent")!.click());
  expect(confirm).toHaveBeenLastCalledWith("newSessionConfirm");
  confirm.mockReturnValue(true);

  // With nothing different saved, Restart is the plain key and asks nothing.
  confirm.mockClear();
  mocks.relaunch.mockClear();
  await render(false, { ...live, runtime: "claude" }, "g_next_start");
  await act(async () => key("relaunchAgent")!.click());
  expect(confirm).not.toHaveBeenCalled();
  expect(mocks.relaunch).toHaveBeenCalledOnce();

  // Stopped, the old observation no longer names it: it is the saved Web Model member.
  await render(false, { ...live, running: false }, "g_next_start");
  expect(key("relaunchAs")).toBeNull();
  expect(key("quitAgent")).toBeNull();
  vi.unstubAllGlobals();
});

it("marks the central reconnect control as the terminal's primary recovery action", async () => {
  const running: Actor = {
    id: "claude",
    title: "Claude",
    runtime: "claude",
    runner_effective: "pty",
    enabled: true,
    running: true,
    runtime_state_source: "terminal",
  };
  mocks.connectionFailed = true;
  await render(false, running, "g_reconnect");
  const actions = [...host.querySelectorAll<HTMLButtonElement>("[data-terminal-primary-action]")];
  expect(actions).toHaveLength(1);
  expect(actions[0].textContent).toContain("reconnect");
});

it.each([true, false])(
  "explains an exhibit refusal in a running terminal (compact: %s)",
  async (compact) => {
    mocks.connectionFailed = true;
    mocks.attachErrorCode = "read_only_terminal";
    await render(
      compact,
      { id: "one", runtime: "custom", runner_effective: "pty", running: true },
      "g_exhibit",
      true,
    );
    expect(host.textContent).toContain("exhibitTerminalDisabled");
    expect(host.textContent).not.toMatch(
      /connecting|connectionLost|connectionRejectedHint|reconnect/i,
    );
  },
);

it("keeps the stopped state and explains why the last output is hidden", async () => {
  mocks.tail.mockResolvedValue({ ok: false, error: { code: "read_only_terminal" } });
  await render(
    false,
    { id: "one", runtime: "custom", runner_effective: "pty", running: false },
    "g_exhibit",
    true,
  );
  expect(host.textContent).not.toContain("noRecentTerminalOutput");
  await act(async () => vi.advanceTimersByTimeAsync(1));
  expect(host.textContent).toContain("loadingLastTerminalOutput");
  await act(async () => vi.advanceTimersByTimeAsync(1000));
  expect(host.textContent).toContain("agentNotRunning");
  expect(host.textContent).toContain("exhibitTerminalDisabled");
  expect(host.textContent).not.toContain("noRecentTerminalOutput");
  expect(host.querySelector("pre")).toBeNull();
});

it("reports an empty stopped terminal only after the read returns empty", async () => {
  mocks.tail.mockResolvedValue({ ok: true, result: { text: "" } });
  await render(true, { id: "one", runtime: "custom", runner_effective: "pty", running: false });
  expect(host.textContent).not.toContain("noRecentTerminalOutput");
  await act(async () => vi.advanceTimersByTimeAsync(1));
  expect(host.textContent).toContain("loadingLastTerminalOutput");
  await act(async () => vi.advanceTimersByTimeAsync(1000));
  expect(host.textContent).toContain("noRecentTerminalOutput");
  expect(host.textContent).not.toContain("exhibitTerminalDisabled");
});

it.each(["pty", "headless"] as const)(
  "offers one launch action in the expanded view for a stopped %s member",
  async (runner) => {
    const stopped: Actor = {
      id: "claude",
      runtime: "claude",
      runner_effective: runner,
      enabled: true,
      running: false,
    };
    await render(false, stopped);
    const launch = host.querySelectorAll<HTMLButtonElement>(
      'button[aria-label="launchAgentLabel"]',
    );
    expect(launch).toHaveLength(1);
    expect(launch[0].hasAttribute("data-terminal-primary-action")).toBe(runner === "pty");
    await act(async () => launch[0].click());
    expect(mocks.launch).toHaveBeenCalledTimes(1);
  },
);

it("opens what a stopped terminal printed at its end, where the reason stands", async () => {
  mocks.tail.mockResolvedValue({ ok: true, result: { text: "Welcome\n\nUnable to connect" } });
  await render(false, {
    id: "claude",
    runtime: "claude",
    runner_effective: "pty",
    enabled: true,
    running: false,
  });
  // The visit activates the tab, and only then is the output asked for.
  await act(async () => vi.advanceTimersByTimeAsync(1));
  await act(async () => vi.advanceTimersByTimeAsync(1000));
  const printed = host.querySelector("pre")!;
  expect(printed.textContent).toContain("Unable to connect");
  // The test has no layout: a browser shows such a box at its end, also when the text grows.
  expect(printed.parentElement!.className).toMatch(/\bflex-col-reverse\b.*\boverflow-auto\b/);
});

it("keeps confirmation visible after Actor refresh without adding read-only controls", async () => {
  const waiting: Actor = {
    id: "claude",
    title: "Claude",
    runtime: "claude",
    runner_effective: "pty",
    running: true,
    runtime_state_source: "terminal",
    runtime_confirmation_required: true,
  };
  // The existing transport mock keeps this a component contract, not a real PTY test.
  await render(true, waiting, "g_confirmation", true, false);
  const notice = host.querySelector("[data-runtime-confirmation]")!;
  expect(notice.getAttribute("role")).toBe("status");
  // The header names the state; the notice says once what to do.
  expect(notice.textContent).toBe("runtimeConfirmationHint");
  expect(host.textContent).toContain("runtimeConfirmationPending");
  expect(notice.querySelector("button,input")).toBeNull();
  expect(mocks.launch).not.toHaveBeenCalled();
  expect(mocks.pause).not.toHaveBeenCalled();
  await render(
    true,
    { ...waiting, runtime_confirmation_required: false },
    "g_confirmation",
    true,
    false,
  );
  expect(host.querySelector("[data-runtime-confirmation]")).toBeNull();
});

it("says a stopped Claude did not finish starting only when the daemon reports the pause", async () => {
  const stopped: Actor = {
    id: "claude",
    title: "Claude",
    runtime: "claude",
    runner_effective: "pty",
    enabled: true,
    running: false,
  };
  await render(false, { ...stopped, runtime_confirmation_paused: true }, "g_confirmation");
  const notice = host.querySelector('[data-runtime-confirmation="paused"]')!;
  expect(notice.getAttribute("role")).toBe("status");
  expect(notice.textContent).toBe("runtimeStartupInputPausedHint");
  expect(host.textContent).toContain("runtimeStartupInputPaused");
  // Without a Launch control the state stays named, but no instruction is shown.
  await render(false, { ...stopped, runtime_confirmation_paused: true }, "g_confirmation", true);
  expect(host.querySelector("[data-runtime-confirmation]")).toBeNull();
  expect(host.textContent).toContain("runtimeStartupInputPaused");
  for (const paused of [false, undefined]) {
    await render(false, { ...stopped, runtime_confirmation_paused: paused }, "g_confirmation");
    expect(host.querySelector("[data-runtime-confirmation]")).toBeNull();
    expect(host.textContent).not.toContain("runtimeStartupInputPaused");
  }
});

it("shows a terminal's startup wait only after the delay and releases that terminal", async () => {
  const generation = "2026-11-18T00:00:00.000001Z";
  const waiting: Actor = {
    id: "kiro",
    title: "Kiro",
    runtime: "kiro",
    runner_effective: "pty",
    running: true,
    runtime_state_source: "terminal",
    runtime_startup_input: { generation },
  };
  mocks.release.mockResolvedValue({ ok: true, result: { released: true } });
  // The transport is mocked, as in the confirmation test: a hidden tab builds no terminal.
  await render(true, waiting, "g_startup", false, false);
  // An ordinary start reaches its input within seconds, so nothing is shown yet.
  expect(host.querySelector("[data-runtime-confirmation]")).toBeNull();
  expect(host.textContent).not.toContain("runtimeStartupInputPending");
  await act(async () => {
    vi.advanceTimersByTime(STARTUP_INPUT_WAIT_SHOWN_AFTER_MS);
  });
  const notice = host.querySelector('[data-runtime-confirmation="startup"]')!;
  expect(notice.getAttribute("role")).toBe("status");
  expect(notice.textContent).toContain("runtimeStartupInputHint");
  expect(notice.textContent).not.toContain("runtimeStartupInputHintCodex");
  expect(host.textContent).toContain("runtimeStartupInputPending");
  const button = notice.querySelector("button")!;
  expect(button.textContent).toBe("runtimeStartupInputRelease");
  expect(button.title).toBe("runtimeStartupInputReleaseTitle");
  await act(async () => button.click());
  expect(mocks.release).toHaveBeenCalledTimes(1);
  expect(mocks.release).toHaveBeenCalledWith("g_startup", "kiro", generation);
  expect(mocks.refresh).toHaveBeenCalledWith("g_startup");
  expect(mocks.error).not.toHaveBeenCalled();
  expect(mocks.launch).not.toHaveBeenCalled();
  // A retired runtime takes no new work, so CCCC offers no release into it.
  await render(true, { ...waiting, runtime_retired: true }, "g_startup", false, false);
  expect(host.querySelector("[data-runtime-confirmation]")).toBeNull();
  // A read-only viewer sees the state but gets no control.
  await render(true, waiting, "g_startup", true, false);
  expect(host.querySelector("[data-runtime-confirmation]")).toBeNull();
  expect(host.textContent).toContain("runtimeStartupInputPending");
  // The terminal reached its input: the state and the notice go.
  await render(true, { ...waiting, runtime_startup_input: null }, "g_startup", false, false);
  expect(host.querySelector("[data-runtime-confirmation]")).toBeNull();
  expect(host.textContent).not.toContain("runtimeStartupInputPending");
});

it("asks a held Codex terminal to finish sign-in first, judged by the running runtime", async () => {
  // A managed session reports its live runtime; a primary PTY reports none (actor_listing.rs).
  const codex: Actor = {
    id: "codex",
    title: "Codex",
    runtime: "codex",
    effective_runtime: "codex",
    runner_effective: "pty",
    running: true,
    runtime_state_source: "managed_session",
    runtime_startup_input: { generation: "2026-12-19T00:00:00.000001Z" },
  };
  const kiro: Actor = {
    id: "kiro",
    title: "Kiro",
    runtime: "codex",
    runner_effective: "pty",
    running: true,
    runtime_state_source: "terminal",
    runtime_startup_input: { generation: "2026-12-19T00:00:00.000002Z" },
  };
  const hint = () => host.querySelector('[data-runtime-confirmation="startup"]')?.textContent ?? "";
  await render(true, codex, "g_codex_startup", false, false);
  // The same delay applies, so a terminal that reports its conversation quickly shows nothing.
  expect(host.querySelector("[data-runtime-confirmation]")).toBeNull();
  await act(async () => {
    vi.advanceTimersByTime(STARTUP_INPUT_WAIT_SHOWN_AFTER_MS);
  });
  expect(hint()).toContain("runtimeStartupInputHintCodex");
  expect(hint()).toContain("runtimeStartupInputRelease");
  // Saving Pi for the next launch does not change the Codex terminal that is waiting now.
  await render(true, { ...codex, runtime: "pi" }, "g_codex_startup", false, false);
  expect(hint()).toContain("runtimeStartupInputHintCodex");
  // A waiting Kiro terminal keeps its own advice even after Codex is saved for the next launch.
  await render(true, kiro, "g_codex_startup", false, false);
  await act(async () => {
    vi.advanceTimersByTime(STARTUP_INPUT_WAIT_SHOWN_AFTER_MS);
  });
  expect(hint()).toContain("runtimeStartupInputHint");
  expect(hint()).not.toContain("runtimeStartupInputHintCodex");
});

it("explains a retired runtime above a stopped ACP member's history", async () => {
  const retired: Actor = {
    id: "old",
    title: "Old",
    runtime: "cursor",
    runtime_mode: "acp",
    runner_effective: "headless",
    enabled: true,
    running: false,
    runtime_retired: true,
  };
  await render(false, retired, "g_retired");
  const notice = host.querySelector('[data-settings-notice="warning"]');
  expect(notice?.textContent).toContain("runtime_retired");
  expect(notice?.getAttribute("role")).toBe("status");
});

it("reports a replaced terminal instead of releasing input into it", async () => {
  const waiting: Actor = {
    id: "kimi",
    runtime: "kimi",
    runner_effective: "pty",
    running: true,
    runtime_state_source: "terminal",
    runtime_startup_input: { generation: "2026-11-18T00:00:01.000001Z" },
  };
  mocks.release.mockResolvedValue({
    ok: false,
    error: { code: "runtime_session_changed", message: "the terminal session changed" },
  });
  await render(true, waiting, "g_startup", false, false);
  await act(async () => {
    vi.advanceTimersByTime(STARTUP_INPUT_WAIT_SHOWN_AFTER_MS);
  });
  await act(async () =>
    host.querySelector<HTMLButtonElement>('[data-runtime-confirmation="startup"] button')!.click(),
  );
  expect(mocks.error).toHaveBeenCalledWith("runtime_session_changed: the terminal session changed");
  expect(mocks.refresh).toHaveBeenCalledWith("g_startup");
});

it("names a terminal that closed before its startup input", async () => {
  const stopped: Actor = {
    id: "devin",
    runtime: "devin",
    runner_effective: "pty",
    enabled: true,
    running: false,
    runtime_confirmation_paused: true,
  };
  await render(false, stopped, "g_startup");
  const notice = host.querySelector('[data-runtime-confirmation="paused"]')!;
  expect(notice.textContent).toBe("runtimeStartupInputPausedHint");
  expect(host.textContent).toContain("runtimeStartupInputPaused");
});

it("names Hermes's first setup in its terminal and after it ended unfinished", async () => {
  const hermes: Actor = {
    id: "hermes",
    title: "Hermes",
    runtime: "hermes",
    runner_effective: "pty",
    enabled: true,
    running: true,
    runtime_state_source: "terminal",
    runtime_confirmation_required: true,
  };
  await render(true, hermes, "g_setup", true, false);
  const pending = host.querySelector('[data-runtime-confirmation="pending"]')!;
  expect(pending.textContent).toBe("runtimeSetupHint");
  expect(host.textContent).toContain("runtimeSetupPending");
  expect(host.textContent).not.toContain("runtimeConfirmationPending");
  await render(
    false,
    {
      ...hermes,
      running: false,
      runtime_confirmation_required: false,
      runtime_confirmation_paused: true,
    },
    "g_setup",
  );
  const paused = host.querySelector('[data-runtime-confirmation="paused"]')!;
  expect(paused.textContent).toBe("runtimeSetupPausedHint");
  expect(host.textContent).toContain("runtimeSetupPaused");
  expect(host.textContent).not.toContain("runtimeStartupInputPaused");
});

it("keeps distinct LCD status shapes and their accessible Actor labels", async () => {
  const managed: Actor = {
    id: "managed",
    runtime: "pi",
    enabled: true,
    running: true,
    runner_effective: "headless",
    runtime_state_source: "managed_session",
    effective_working_state: "working",
  };
  await render(true, managed, "g_managed");
  const status = () => host.querySelector('[data-terminal-title-bar] [role="img"]');
  expect(status()?.getAttribute("aria-label")).toBe("working");
  expect(status()?.getAttribute("data-lcd-shape")).toBe("run");

  await render(true, { ...managed, effective_working_state: "error" }, "g_managed");
  expect(status()?.getAttribute("aria-label")).toBe("common:error");
  expect(status()?.textContent).toBe("×");

  await render(true, { ...managed, running: false }, "g_managed");
  expect(status()?.getAttribute("aria-label")).toBe("stopped");
  expect(status()?.getAttribute("data-lcd-shape")).toBe("stop");
});

it.each([false, true])(
  "shows a GET-projected managed turn error without offering Start (compact=%s)",
  async (compact) => {
    const managedActor: Actor = {
      id: "managed",
      runtime: "pi",
      enabled: true,
      running: true,
      runner_effective: "headless",
      runtime_state_source: "managed_session",
      effective_working_state: "error",
      effective_working_reason: "Synthetic model rejection",
    };
    await render(compact, managedActor, "g_managed");
    expect(host.textContent).toContain("common:error");
    expect(host.querySelector('button[aria-label="launchAgentLabel"]')).toBeNull();
    if (compact) {
      expect(host.querySelector('[role="img"][aria-label="common:error"]')).not.toBeNull();
    } else {
      const pause = host.querySelector<HTMLButtonElement>('button[aria-label="quitAgent"]')!;
      expect(pause).not.toBeNull();
      await act(async () => pause.click());
      expect(mocks.pause).toHaveBeenCalledOnce();
    }
    await render(
      compact,
      {
        ...managedActor,
        effective_working_state: "working",
        effective_working_reason: "headless_turn_active",
      },
      "g_managed",
    );
    expect(host.textContent).not.toContain("common:error");
  },
);
it("keeps access pause reachable for an enabled Dots Actor in a stopped Group without changing actual status", async () => {
  await render(false);
  expect(host.textContent).toContain("dotsActor.phases.unconfigured");
  expect(mocks.browser).not.toHaveBeenCalled();
  const pause = host.querySelector<HTMLButtonElement>('button[aria-label="dotsPause"]')!;
  expect(pause).not.toBeNull();
  expect(host.querySelector('button[aria-label="launchAgentLabel"]')).toBeNull();
  expect(host.querySelector('button[aria-label="newSessionAgent"]')).toBeNull();
  await act(async () => pause.click());
  expect(mocks.pause).toHaveBeenCalledOnce();
  expect(mocks.launch).not.toHaveBeenCalled();
});
it("offers the same local pause in the compact Actor controls", async () => {
  await render(true);
  await act(async () =>
    host.querySelector<HTMLButtonElement>('button[aria-label="actorControls"]')!.click(),
  );
  const pause = [...document.querySelectorAll("button")].find(
    (button) => button.textContent === "dotsPause",
  )!;
  expect(pause).toBeDefined();
  await act(async () => pause.click());
  expect(mocks.pause).toHaveBeenCalledOnce();
});

it("uses the runtime pane's authoritative Dots phase in its header instead of generic Waiting", async () => {
  await render(false, { ...actor, running: true, effective_working_state: "waiting" });
  const header = host.querySelector('[id="runtime-inspector-g_dot-dot"]')!.parentElement!
    .parentElement!.parentElement!;
  expect(header.textContent).toContain("settings:dotsActor.phases.unconfigured");
  expect(header.textContent).not.toContain(" • waiting");
  expect(host.textContent).not.toContain("noAgentStateYet");
  expect(mocks.load).toHaveBeenCalledOnce();
  const connect = [...host.querySelectorAll<HTMLButtonElement>("button")].find(
    (button) => button.textContent === "dotsActor.connect",
  )!;
  expect(connect.disabled).toBe(false);
  await act(async () => connect.click());
  expect(mocks.update).toHaveBeenCalledWith("g_dot", "dot", "connect", undefined);
  expect(mocks.edit).not.toHaveBeenCalled();
});

it("opens the shared ChatGPT settings directly without Actor editing", async () => {
  await render(false);
  const shared = [...host.querySelectorAll<HTMLButtonElement>("button")].find(
    (button) => button.textContent === "dotsActor.sharedSettings",
  )!;
  expect(shared).toBeDefined();
  await act(async () => shared.click());
  expect(mocks.settings).toHaveBeenCalledWith({
    scope: "global",
    tab: "webModels",
    webModelProvider: "chatgpt_web",
    webModelSection: "connector",
  });
  expect(mocks.edit).not.toHaveBeenCalled();
});

it("does not carry a previous Group's ready phase into the new Actor header while its read is pending", async () => {
  mocks.load.mockResolvedValue(dotsState({ connected: true, subscribed: true, phase: "ready" }));
  await render(true, { ...actor, running: true, effective_working_state: "waiting" });
  expect(host.querySelector("[data-terminal-title-bar]")?.textContent).toContain(
    "settings:dotsActor.phases.ready",
  );
  let finish!: (value: ReturnType<typeof dotsState>) => void;
  mocks.load.mockImplementationOnce(
    () =>
      new Promise((resolve) => {
        finish = resolve;
      }),
  );
  await render(
    true,
    { ...actor, id: "dot-b", running: true, effective_working_state: "waiting" },
    "g_b",
  );
  expect(host.querySelector("[data-terminal-title-bar]")?.textContent).not.toContain(
    "settings:dotsActor.phases.ready",
  );
  expect(host.querySelector("[data-terminal-title-bar]")?.textContent).not.toContain("waiting");
  await act(async () => finish(dotsState({ group_id: "g_b", actor_id: "dot-b" })));
  expect(host.querySelector("[data-terminal-title-bar]")?.textContent).toContain(
    "settings:dotsActor.phases.unconfigured",
  );
});

it("does not show a running indicator for an unpaired Dot with a valid subscription", async () => {
  mocks.load.mockResolvedValue(
    dotsState({ connected: true, paired: false, subscribed: true, phase: "waiting_pairing" }),
  );
  await render(true, { ...actor, running: true, effective_working_state: "waiting" });
  const indicator = host.querySelector(
    '[role="img"][aria-label="settings:dotsActor.phases.waiting_pairing"]',
  );
  expect(indicator).not.toBeNull();
  expect(indicator?.getAttribute("data-lcd-shape")).toBe("stop");
});

it("retains the working indicator for an accepted task after its event subscription expires", async () => {
  mocks.load.mockResolvedValue(
    dotsState({
      connected: true,
      subscribed: false,
      phase: "working",
      active_turn_id: "accepted-turn",
      subscription_expires_at: Date.now() - 1_000,
    }),
  );
  await render(true, { ...actor, running: true, effective_working_state: "waiting" });
  const indicator = host.querySelector(
    '[role="img"][aria-label="settings:dotsActor.phases.working"]',
  );
  expect(indicator).not.toBeNull();
  expect(indicator?.getAttribute("data-lcd-shape")).toBe("run");
});

it("shows an administrator-managed connection for a Group writer without fetching restricted Dots state or losing local Pause", async () => {
  mocks.access = false;
  await render(false, { ...actor, running: true, effective_working_state: "waiting" });
  expect(host.textContent).toContain("settings:dotsActor.adminStatus");
  expect(host.textContent).toContain("dotsActor.adminManaged");
  expect(mocks.load).not.toHaveBeenCalled();
  expect(mocks.update).not.toHaveBeenCalled();
  expect(host.querySelector('button[aria-label="dotsPause"]')).not.toBeNull();
  expect(host.textContent).not.toContain(" • waiting");
  await act(async () => vi.advanceTimersByTimeAsync(4_000));
  expect(mocks.load).not.toHaveBeenCalled();
});

it.each(["working", "interrupted"])(
  "keeps one Grok access control in the detail footer during %s work",
  async (phase) => {
    mocks.load.mockResolvedValue({
      ok: true,
      result: {
        group_id: "g_dot",
        actor_id: "bot",
        connected: true,
        bound: true,
        configured: true,
        enabled: true,
        phase,
        pending_count: 0,
        active_turn_id: "unfinished-turn",
      },
    });
    await render(false, { ...actor, id: "bot", runtime: "grok_web_model" });
    const controls = [...host.querySelectorAll<HTMLButtonElement>("button")].filter(
      (button) =>
        button.getAttribute("aria-label") === "dotsPause" ||
        button.textContent === "actors:dotsPause",
    );
    expect(controls).toHaveLength(1);
    expect(controls[0].getAttribute("aria-label")).toBe("dotsPause");
    await act(async () => controls[0].click());
    expect(mocks.pause).toHaveBeenCalledOnce();
    expect(mocks.update).not.toHaveBeenCalled();
  },
);

it("renders a Grok native pane and task status without a terminal or browser", async () => {
  mocks.load.mockResolvedValue({
    ok: true,
    result: {
      group_id: "g_dot",
      actor_id: "bot",
      connected: true,
      bound: true,
      configured: true,
      enabled: true,
      phase: "working",
      pending_count: 2,
    },
  });
  const grok = { ...actor, id: "bot", runtime: "grok_web_model" } as Actor;
  await render(true, grok);
  expect(mocks.browser).not.toHaveBeenCalled();
  expect(host.textContent).toContain("settings:grokWebhook.phase.working");
  expect(host.textContent).toContain("grokActor.configured");
  expect(host.querySelector("select")).toBeNull();
  await act(async () =>
    [...host.querySelectorAll("button")]
      .find((b) => b.textContent === "grokActor.connectionSettings")!
      .click(),
  );
  expect(mocks.edit).toHaveBeenCalledWith(grok, "chatgpt");
});

it("uses the footer's single Actor editor entry for a configured Dots pane", async () => {
  mocks.load.mockResolvedValue(
    dotsState({ connected: true, paired: true, subscribed: true, phase: "ready" }),
  );
  await render(false);
  expect(host.textContent).not.toContain("dotsActor.connectionSettings");
  expect(host.querySelector('section[aria-label="dotsActor.connectionSettings"]')).toBeNull();
  await act(async () =>
    host.querySelector<HTMLButtonElement>('[aria-label="editAgentConfig"]')!.click(),
  );
  expect(mocks.edit).toHaveBeenCalledOnce();
  expect(mocks.update).not.toHaveBeenCalled();
});

it("uses CCCC access controls and a shared-login destination for the browser runtime", async () => {
  const browserActor = { ...actor, runtime: "web_model", running: false } as Actor;
  await render(false, browserActor);
  expect(host.querySelector('[aria-label="dotsPause"]')).not.toBeNull();
  expect(host.querySelector('[aria-label="quitAgent"]')).toBeNull();
  expect(host.querySelector('[aria-label="sendInterruptLabel"]')).toBeNull();
  expect(host.querySelector('[aria-label="relaunchAgent"]')).toBeNull();
  expect(host.textContent).toContain("webAccessEnabled");
  const props = mocks.browser.mock.calls.at(-1)![0];
  expect(props.canAccessConnection).toBe(true);
  await act(async () => props.onOpenSharedSettings());
  expect(mocks.settings).toHaveBeenCalledWith({
    scope: "global",
    tab: "webModels",
    webModelProvider: "chatgpt_web",
    webModelSection: "login",
  });
});
it("does not fetch restricted Grok state for a Group writer", async () => {
  mocks.access = false;
  await render(false, { ...actor, runtime: "grok_web_model", running: true } as Actor);
  expect(mocks.load).not.toHaveBeenCalled();
  expect(mocks.browser).not.toHaveBeenCalled();
  expect(host.textContent).toContain("grokActor.adminManaged");
  expect(host.querySelector('button[aria-label="dotsPause"]')).not.toBeNull();
});

it.each([
  ["a read-only exhibit", true, true],
  ["a Group writer without connection access", false, false],
])("shows the managed Grok status instead of loading for %s", async (_, access, readOnly) => {
  mocks.access = access;
  const grok = { ...actor, runtime: "grok_web_model", running: true } as Actor;
  await render(true, grok, "g_dot", readOnly);
  expect(mocks.load).not.toHaveBeenCalled();
  const header = host.querySelector("[data-terminal-title-bar]")!;
  expect(header.textContent).toContain("settings:dotsActor.adminStatus");
  expect(header.textContent).not.toContain("grokActor.adminManaged");
  expect(host.textContent).toContain("grokActor.adminManaged");
  expect(host.textContent).not.toContain("common:loading");
  // The shape follows the actor record, not a state this viewer cannot read.
  const shape = () =>
    host.querySelector('[data-terminal-title-bar] [role="img"]')?.getAttribute("data-lcd-shape");
  expect(shape()).toBe("idle");
  await render(true, { ...grok, effective_working_state: "working" }, "g_dot", readOnly);
  expect(shape()).toBe("run");
  await render(true, { ...grok, enabled: false, running: false }, "g_dot", readOnly);
  expect(shape()).toBe("stop");
});

it("does not carry a Dot's state into Grok after a runtime change", async () => {
  mocks.load.mockResolvedValue(dotsState({ connected: true, subscribed: true, phase: "ready" }));
  await render(true);
  let finish!: (value: unknown) => void;
  mocks.load.mockReturnValueOnce(
    new Promise((r) => {
      finish = r;
    }),
  );
  await render(true, { ...actor, runtime: "grok_web_model" } as Actor);
  expect(host.querySelector("[data-terminal-title-bar]")?.textContent).not.toContain(
    "settings:grokWebhook.phase.ready",
  );
  await act(async () =>
    finish({
      ok: true,
      result: {
        group_id: "g_dot",
        actor_id: "dot",
        connected: true,
        bound: false,
        configured: false,
        enabled: true,
        phase: "unconfigured",
        pending_count: 0,
      },
    }),
  );
  expect(host.querySelector("[data-terminal-title-bar]")?.textContent).toContain(
    "settings:grokWebhook.phase.unconfigured",
  );
});

it("passes the same instance-connection permission to the ChatGPT browser panel", async () => {
  mocks.access = false;
  await render(false, { ...actor, runtime: "web_model" });
  expect(mocks.browser).toHaveBeenCalled();
  const props = mocks.browser.mock.calls.at(-1)![0];
  expect(props.canAccessConnection).toBe(false);
  expect(props.onOpenSharedSettings).toBeUndefined();
});

const nativeActor: Actor = {
  id: "native",
  runtime: "codex",
  external_session_id: "codex:fixture",
  enabled: true,
  running: false,
  runner_effective: "headless",
  runtime_state_source: "external_session",
  effective_working_state: "waiting",
};

it.each([false, true])(
  "distinguishes native access, Group lifecycle and actual receive availability (compact=%s)",
  async (compact) => {
    const cases = [
      ["active", false, false, "webAccessPaused"],
      ["active", false, true, "webAccessPaused"],
      ["paused", true, false, "nativeSession.groupPaused"],
      ["paused", true, true, "nativeSession.groupPaused"],
      ["stopped", true, false, "nativeSession.groupStopped"],
      ["stopped", true, true, "nativeSession.groupStopped"],
      ["active", true, false, "nativeSession.unavailable"],
      ["idle", true, false, "nativeSession.unavailable"],
      ["idle", true, true, "nativeSession.available"],
      ["active", true, true, "nativeSession.available"],
    ] as const;
    for (const [state, enabled, running, status] of cases) {
      mocks.groupDoc = { group_id: "g_dot", state };
      await render(compact, { ...nativeActor, enabled, running });
      expect(host.textContent).toContain(status);
      expect(host.querySelector('[role="status"]')?.textContent).toBe(status);
      if (status !== "nativeSession.unavailable")
        expect(host.textContent).not.toContain("nativeSession.unavailable");
      if (compact) {
        const header = host.querySelector("[data-terminal-title-bar]")!;
        expect(header.textContent).toContain(status);
        const indicator = header.querySelector('[role="img"]')!;
        expect(indicator.getAttribute("aria-label")).toBe(status);
        expect(indicator.getAttribute("data-lcd-shape")).toBe(
          status === "nativeSession.available" ? "idle" : "stop",
        );
      }
    }
    expect(mocks.load).not.toHaveBeenCalled();
    expect(mocks.browser).not.toHaveBeenCalled();
    expect(host.querySelector(".xterm")).toBeNull();
  },
);

it.each([false, true])(
  "does not diagnose native failure from a missing or different Group snapshot (compact=%s)",
  async (compact) => {
    for (const groupDoc of [
      null,
      { group_id: "g_other", state: "paused" } as GroupDoc,
      { group_id: "g_dot" },
    ]) {
      mocks.groupDoc = groupDoc;
      await render(compact, nativeActor);
      expect(host.querySelector('[role="status"]')?.textContent).toBe("common:loading");
      expect(host.textContent).not.toContain("nativeSession.unavailable");
      expect(host.textContent).not.toContain("nativeSession.groupPaused");
    }
  },
);

it.each([false, true])(
  "reads private native recovery only for a visible, writable administrator outside settings (compact=%s)",
  async (compact) => {
    const pausedActor = { ...nativeActor, enabled: false };
    await render(compact, pausedActor, "g_dot", false, false);
    expect(mocks.recovery).not.toHaveBeenCalled();
    mocks.settingsOpen = true;
    await render(compact, pausedActor);
    expect(mocks.recovery).not.toHaveBeenCalled();
    mocks.settingsOpen = false;
    mocks.access = false;
    await render(compact, pausedActor);
    expect(mocks.recovery).not.toHaveBeenCalled();
    mocks.access = true;
    await render(compact, pausedActor, "g_dot", true);
    expect(mocks.recovery).not.toHaveBeenCalled();

    await render(compact, pausedActor);
    expect(mocks.recovery).toHaveBeenCalledExactlyOnceWith("g_dot", "native");
    expect(host.querySelector('[role="status"]')?.textContent).toBe("webAccessPaused");
    expect(host.textContent).toContain("nativeSession.recovery.states.connected");
    expect(host.querySelector("pre code")?.textContent).toBe(
      "CCCC_HOME='/synthetic/cccc' codex resume 'fixture'",
    );
    const copy = [...host.querySelectorAll("button")].find(
      (button) => button.textContent === "nativeSession.recovery.copyCommand",
    )!;
    expect(copy.disabled).toBe(false);

    mocks.settingsOpen = true;
    await render(compact, pausedActor);
    expect(host.querySelector("pre code")).toBeNull();
    await act(async () => vi.advanceTimersByTimeAsync(9000));
    expect(mocks.recovery).toHaveBeenCalledOnce();
    mocks.settingsOpen = false;
    await render(compact, pausedActor);
    expect(mocks.recovery).toHaveBeenCalledTimes(2);
    await render(compact, pausedActor, "g_dot", true);
    expect(host.querySelector("pre code")).toBeNull();
    await act(async () => vi.advanceTimersByTimeAsync(9000));
    expect(mocks.recovery).toHaveBeenCalledTimes(2);
  },
);

it.each([false, true])(
  "resumes native membership without fake runtime controls and preserves read-only gating (compact=%s)",
  async (compact) => {
    mocks.access = false;
    await render(compact, { ...nativeActor, enabled: false });
    const resume = host.querySelector<HTMLButtonElement>('button[aria-label="dotsResume"]')!;
    expect(resume).not.toBeNull();
    expect(host.querySelector('button[aria-label="dotsEnable"]')).toBeNull();
    await act(async () => resume.click());
    expect(mocks.launch).toHaveBeenCalledOnce();
    await render(compact, nativeActor);
    if (compact) {
      await act(async () =>
        host.querySelector<HTMLButtonElement>('button[aria-label="actorControls"]')!.click(),
      );
      const pause = [...document.querySelectorAll("button")].find(
        (button) => button.textContent === "dotsPause",
      )!;
      expect(document.body.textContent).not.toContain("terminalHistory");
      expect(document.body.textContent).not.toContain("relaunch");
      expect(document.body.textContent).not.toContain("newSession");
      await act(async () => pause.click());
    } else {
      await act(async () =>
        host.querySelector<HTMLButtonElement>('button[aria-label="dotsPause"]')!.click(),
      );
      for (const label of [
        "newSessionAgent",
        "relaunchAgent",
        "sendInterruptLabel",
        "terminalHistory",
      ]) {
        expect(host.querySelector(`button[aria-label="${label}"]`)).toBeNull();
      }
    }
    expect(mocks.pause).toHaveBeenCalledOnce();
    expect(mocks.load).not.toHaveBeenCalled();
    expect(mocks.update).not.toHaveBeenCalled();
    await render(compact, nativeActor, "g_dot", true);
    for (const label of [
      "dotsPause",
      "dotsResume",
      "editAgentConfig",
      "removeAgent",
      "actorControls",
    ]) {
      expect(host.querySelector(`button[aria-label="${label}"]`)).toBeNull();
    }
  },
);

it("says which change kept a stopped member from resuming, and not while it runs", async () => {
  const refused: Actor = {
    id: "refused",
    title: "Refused",
    runtime: "claude",
    runner_effective: "headless",
    enabled: true,
    running: false,
    runtime_session_status: "resume_failed",
    runtime_session_refused_reason: "resume_workspace",
  };
  await render(false, refused, "g_refused");
  const notice = host.querySelector('[data-resume-refused="resume_workspace"]');
  expect(notice?.textContent).toContain("common:resumeRefused.title");
  expect(notice?.textContent).toContain("common:resumeRefused.reasons.resume_workspace");
  expect(notice?.textContent).toContain("common:resumeRefused.next");
  // It takes the place of a failed resume's notice rather than stacking on it.
  expect(host.textContent).not.toContain("runtimeResumeFailedTitle");
  await render(
    false,
    { ...refused, runtime_session_refused_reason: "resume_elsewhere" },
    "g_refused",
  );
  expect(host.querySelector("[data-resume-refused]")).toBeNull();
  await render(false, { ...refused, running: true }, "g_refused");
  expect(host.querySelector("[data-resume-refused]")).toBeNull();
});

it("asks for a manual start only while the member is shown stopped", async () => {
  const gated: Actor = {
    id: "ds",
    runtime: "deepseek",
    runner: "headless",
    runner_effective: "headless",
    runtime_state_source: "managed_session",
    enabled: true,
    running: false,
    effective_working_state: "stopped",
    runtime_manual_start_required: true,
  };
  const banner = () => host.querySelector("[data-manual-start-required]");
  const button = (label: string) => host.querySelector(`button[aria-label="${label}"]`);
  await render(false, gated, "g_ds");
  expect(banner()?.textContent).toContain("runtimeManualStartRequired");
  expect(button("launchAgentLabel")).not.toBeNull();
  // Shown as running, the member offers Stop: no request to start it as well.
  mocks.assumeRunning = true;
  await render(false, gated, "g_ds");
  expect(banner()).toBeNull();
  expect(button("launchAgentLabel")).toBeNull();
  expect(button("quitAgent")).not.toBeNull();
});
