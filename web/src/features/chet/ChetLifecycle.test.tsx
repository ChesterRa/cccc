// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";
import type { ChetStatus } from "../../services/api/chet";
import { CodexVoiceAnalystPane, ChetActivityToggle } from "../codexVoice/CodexVoiceConsolePanes";
import type { CodexVoiceSessionController } from "../codexVoice/useCodexVoiceSessionController";
import { ChetConversationPane } from "./ChetConversationPane";
import { ChetLifecycleKey } from "./ChetLifecycleKey";
import {
  chetDim,
  chetDimTipKey,
  chetLifecycle,
  chetLifecycleHeld,
  chetLifecycleNoteKey,
  chetPause,
  type ChetLifecycle,
} from "./chetLifecycle";
import { chetConversationStub } from "./chetTestSupport";
import type { ChetConversation } from "./useChetConversation";

vi.mock("react-i18next", () => ({
  useTranslation: () => ({
    t: (key: string, options?: Record<string, unknown>) =>
      options ? `${key}:${JSON.stringify(options)}` : key,
  }),
}));
vi.mock("../../components/LazyMarkdownRenderer", () => ({
  LazyMarkdownRenderer: ({ content }: { content: string }) => <div>{content}</div>,
}));

let host: HTMLDivElement;
let root: Root;
beforeEach(() => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
});
afterEach(() => {
  act(() => root.unmount());
  host.remove();
});

const status = (overrides: Partial<ChetStatus> = {}): ChetStatus => ({
  generation: null,
  preparing: [],
  queued: [],
  working: [],
  history_write_failed: false,
  start_problem: null,
  owner_busy: false,
  manually_stopped: false,
  ...overrides,
});

/** A Chet whose lifecycle has settled where it is. */
const settled = (lifecycle: ChetLifecycle, overrides: Partial<ChetConversation> = {}) =>
  chetConversationStub({ lifecycle, settledLifecycle: lifecycle, ...overrides });

const controllerStub = (overrides: Record<string, unknown> = {}) =>
  ({
    conversation: [],
    call: null,
    analyst: { generation: "g1", structured: false, tui_ready: false },
    readiness: null,
    analystWorking: false,
    isEngaged: false,
    owned: false,
    analystWarning: "",
    cancelInvestigation: vi.fn(),
    startNewAnalyst: vi.fn(),
    updateAnalystSnapshot: vi.fn(),
    ...overrides,
  }) as unknown as CodexVoiceSessionController;

const keyState = (selector: string) => {
  const key = host.querySelector<HTMLButtonElement>(selector);
  return key ? (key.disabled ? "disabled" : "usable") : null;
};
const keys = () => ({ start: keyState("[data-chet-start]"), stop: keyState("[data-chet-stop]") });
const buttonByText = (text: string) =>
  [...host.querySelectorAll("button")].find((button) => button.textContent?.includes(text));

it("reads the stop flag and the confirmed session, a busy owner first", () => {
  expect(chetLifecycle(null)).toBe("unknown");
  expect(chetLifecycle(status({ owner_busy: true, manually_stopped: true, generation: "g" }))).toBe(
    "paused_busy",
  );
  // A busy owner reports no session; that is not a stop.
  expect(chetLifecycle(status({ owner_busy: true }))).toBe("busy");
  expect(chetLifecycle(status({ manually_stopped: true, generation: "g" }))).toBe("stop_pending");
  expect(chetLifecycle(status({ manually_stopped: true }))).toBe("stopped");
  expect(chetLifecycle(status({ generation: "g" }))).toBe("running");
  expect(chetLifecycle(status())).toBe("not_started");

  const all: ChetLifecycle[] = [
    "stopped",
    "stop_pending",
    "paused_busy",
    "busy",
    "running",
    "not_started",
    "unknown",
  ];
  // "Stopped" only once the session has ended; a stop not yet confirmed reads as paused.
  expect(all.map(chetPause)).toEqual(["stopped", "paused", "paused", null, null, null, null]);
  // The head also dims before Chet has started, but only a stop turns requests away.
  expect(all.map(chetDim)).toEqual([
    "stopped",
    "paused",
    "paused",
    null,
    null,
    "not_started",
    null,
  ]);
  expect(["stopped", "paused", "not_started"].map((dim) => chetDimTipKey(dim as never))).toEqual([
    "actors:stopped",
    "modals:chet.lifecycle.paused",
    "modals:chet.lifecycle.notStarted",
  ]);
  expect(all.map(chetLifecycleNoteKey)).toEqual([
    "chet.lifecycle.stoppedNote",
    "chet.lifecycle.stopPendingNote",
    "chet.lifecycle.pausedBusyNote",
    "",
    "",
    "",
    "",
  ]);
  expect(all.filter(chetLifecycleHeld)).toEqual(["paused_busy", "busy", "unknown"]);
});

it("selects launch, running actions or stop retry and keeps the last control while held", () => {
  const show = (chet: ChetConversation) => {
    act(() =>
      root.render(
        <ChetLifecycleKey chet={chet}>
          <span>Actions</span>
        </ChetLifecycleKey>,
      ),
    );
    return keys();
  };
  expect(show(settled("stopped"))).toEqual({ start: "usable", stop: null });
  expect(show(settled("not_started"))).toEqual({ start: "usable", stop: null });
  expect(show(settled("stop_pending"))).toEqual({ start: null, stop: "usable" });
  expect(show(settled("running"))).toEqual({ start: null, stop: null });
  expect(host.textContent).toContain("Actions");
  expect(show(settled("running", { lifecycleAction: "stop" }))).toEqual({
    start: null,
    stop: "disabled",
  });
  expect(host.textContent).toContain("modals:codexVoicePhase.stopping");

  const held = (lifecycle: ChetLifecycle, last: ChetLifecycle | null) =>
    chetConversationStub({ lifecycle, settledLifecycle: last });
  expect(show(held("busy", "running"))).toEqual({ start: null, stop: null });
  expect(host.textContent).toContain("Actions");
  expect(show(held("paused_busy", "stopped"))).toEqual({ start: "disabled", stop: null });
  expect(show(held("unknown", "stop_pending"))).toEqual({ start: null, stop: "disabled" });
  expect(show(held("busy", null))).toEqual({ start: null, stop: null });

  // A start under way says so and cannot be pressed again.
  expect(show(settled("stopped", { lifecycleAction: "start" }))).toEqual({
    start: "disabled",
    stop: null,
  });
  expect(host.textContent).toContain("actors:launching");

  const stopped = settled("stopped");
  show(stopped);
  act(() => host.querySelector<HTMLButtonElement>("[data-chet-start]")!.click());
  expect(stopped.startChet).toHaveBeenCalledOnce();
  const pending = settled("stop_pending");
  show(pending);
  act(() => host.querySelector<HTMLButtonElement>("[data-chet-stop]")!.click());
  expect(pending.stopChet).toHaveBeenCalledOnce();
});

function renderConversation(chet: ChetConversation, controller = controllerStub()) {
  act(() =>
    root.render(
      <ChetConversationPane
        controller={controller}
        chet={chet}
        isDark={false}
        visible
        onReviewRecovery={vi.fn()}
      />,
    ),
  );
}

it("puts a stop that has not finished ahead of the old work on the phone's line", () => {
  const working = controllerStub({ analystWorking: true });
  renderConversation(settled("stop_pending", { draft: "hello" }), working);
  const line = host.querySelector("[data-chet-lifecycle]");
  expect(line?.getAttribute("data-chet-lifecycle")).toBe("stop_pending");
  expect(line?.textContent).toContain("chet.lifecycle.stopPendingNote");
  // The retry is in Chet's title bar, on phones as on desktops.
  expect(line?.querySelector("[data-chet-stop]")).toBeNull();
  expect(host.querySelector("[data-chet-working]")).toBeNull();
  // Nothing new can be sent; the draft stays.
  const send = buttonByText("chet.composer.send")!;
  expect(send.disabled).toBe(true);
  expect(send.title).toBe("chet.lifecycle.stopPendingNote");

  renderConversation(settled("stopped", { draft: "hello" }));
  expect(host.querySelector("[data-chet-lifecycle]")?.textContent).toContain(
    "chet.lifecycle.stoppedNote",
  );
  expect(keys()).toEqual({ start: null, stop: null });

  // Running: the working line keeps the cancel key, now words only.
  renderConversation(settled("running", { draft: "hello" }), working);
  expect(host.querySelector("[data-chet-lifecycle]")).toBeNull();
  const cancel = host.querySelector("[data-chet-working]")?.querySelector("button");
  expect(cancel?.textContent).toBe("actors:acpControls.cancel");
  expect(cancel?.querySelector("svg")).toBeNull();
  expect(buttonByText("chet.composer.send")?.disabled).toBe(false);

  // Not started: no line; a sent message starts Chet as before.
  renderConversation(settled("not_started", { draft: "hello" }));
  expect(host.querySelector("[data-chet-lifecycle], [data-chet-working]")).toBeNull();
  expect(buttonByText("chet.composer.send")?.disabled).toBe(false);
});

it("words only the start and stop failures the status will not explain", () => {
  const noticeFor = (overrides: Partial<ChetConversation>) => {
    renderConversation(settled("running", overrides));
    return host.textContent ?? "";
  };
  expect(
    noticeFor({ lifecycleError: { action: "stop", code: "chet_stop_failed", message: "m" } }),
  ).toContain("chet.lifecycle.stopUnconfirmed");
  expect(
    noticeFor({ lifecycleError: { action: "start", code: "chet_start_failed", message: "m" } }),
  ).toContain("chet.startFailed");
  expect(
    noticeFor({
      lifecycleError: { action: "start", code: "codex_voice_restarting", message: "Restarting" },
    }),
  ).toContain('chet.lifecycle.startFailed:{"error":"Restarting"}');
  expect(
    noticeFor({ statusError: { code: "chet_settings_unavailable", message: "unreadable" } }),
  ).toContain("chet.lifecycle.settingsUnavailable");
  expect(noticeFor({ statusError: { code: "NETWORK_ERROR", message: "offline" } })).toContain(
    'chet.statusUnavailable:{"error":"offline"}',
  );
});

it("fills the Activity pane of a Chet that is not running, with its one Launch key", () => {
  const pane = (chet: ChetConversation | undefined, controller = controllerStub()) =>
    act(() =>
      root.render(
        <CodexVoiceAnalystPane
          controller={controller}
          analystPhase="phase"
          visible
          terminalVisible={false}
          chet={chet}
        />,
      ),
    );
  // Never started: the pane says so and how Chet starts, as a member's says it is not running.
  const noSession = controllerStub({ analyst: null });
  pane(settled("not_started"), noSession);
  expect(host.textContent).toContain("chet.lifecycle.notStartedTitle");
  expect(host.textContent).toContain("chet.lifecycle.notStartedHint");
  expect(host.textContent).not.toContain("codexVoiceAnalystEmptyTitle");
  expect(host.querySelectorAll("[data-chet-start]")).toHaveLength(1);
  expect(keys()).toEqual({ start: "usable", stop: null });
  expect(buttonByText("codexVoiceNewAnalyst")).toBeUndefined();
  expect(host.textContent).not.toContain("phase");

  // Stopped: what the stop's line says moves from the header into the pane, above the same key.
  pane(settled("stopped"), noSession);
  expect(host.querySelector("[data-chet-lifecycle-note]")).toBeNull();
  expect(host.textContent).not.toContain("chet.lifecycle.stoppedNote");
  expect(host.textContent).toContain("chet.lifecycle.stoppedTitle");
  expect(host.textContent).toContain("chet.lifecycle.stoppedHint");
  expect(host.textContent).not.toContain("chet.lifecycle.notStartedTitle");
  expect(host.querySelectorAll("[data-chet-start]")).toHaveLength(1);
  expect(keys()).toEqual({ start: "usable", stop: null });
  expect(host.textContent).not.toContain("phase");

  // Until this page lets go of the last session, the header says the stop; the keys, and a new
  // session, are in Chet's title bar.
  pane(settled("stopped"));
  expect(host.querySelector("[data-chet-lifecycle-note]")?.textContent).toBe(
    "chet.lifecycle.stoppedNote",
  );
  expect(keys()).toEqual({ start: null, stop: null });
  expect(buttonByText("codexVoiceNewAnalyst")).toBeUndefined();

  // A stop that has not finished keeps its warning in the header.
  pane(settled("stop_pending"));
  expect(host.querySelector("[data-chet-lifecycle-note]")?.textContent).toBe(
    "chet.lifecycle.stopPendingNote",
  );
  expect(keys()).toEqual({ start: null, stop: null });

  // While Chet's owner is busy, maybe starting, the pane does not say Chet has not started;
  // the title bar keeps the last Launch key in sight (see ChetHeadActions).
  pane(chetConversationStub({ lifecycle: "busy", settledLifecycle: "not_started" }), noSession);
  expect(host.textContent).not.toContain("chet.lifecycle.notStartedTitle");
  expect(host.textContent).toContain("codexVoiceAnalystEmptyTitle");
  expect(keys()).toEqual({ start: null, stop: null });
  pane(
    chetConversationStub({
      lifecycle: "busy",
      settledLifecycle: "stopped",
      lifecycleAction: "start",
    }),
    noSession,
  );
  expect(keys()).toEqual({ start: null, stop: null });
  expect(host.textContent).not.toContain("chet.lifecycle.stoppedNote");

  // Running: the header keeps the phase and the key that cancels work; Chet's other keys,
  // a new session among them, are in its title bar.
  pane(settled("running"));
  expect(host.querySelector("[data-chet-lifecycle-note]")).toBeNull();
  expect(host.textContent).toContain("phase");
  expect(buttonByText("codexVoiceNewAnalyst")).toBeUndefined();
  expect(keys()).toEqual({ start: null, stop: null });

  const working = controllerStub({ analystWorking: true });
  pane(settled("running"), working);
  const cancel = buttonByText("actors:acpControls.cancel");
  expect(cancel).toBeDefined();
  act(() => cancel!.click());
  expect(working.cancelInvestigation).toHaveBeenCalledOnce();
  expect(cancel?.querySelector("svg")).toBeNull();
  expect(keys()).toEqual({ start: null, stop: null });

  // A host without Chet's lifecycle offers neither key.
  pane(undefined);
  expect(keys()).toEqual({ start: null, stop: null });
});

it("lets the collapsed Activity bar say why Chet takes no requests", () => {
  act(() =>
    root.render(
      <ChetActivityToggle
        controller={controllerStub()}
        analystPhase="phase"
        notReady
        attentionCount={0}
        expanded={false}
        hasNewResult={false}
        onToggle={vi.fn()}
        lifecycle="paused_busy"
      />,
    ),
  );
  const note = host.querySelector("[data-chet-lifecycle-note]");
  expect(note?.textContent).toContain("chet.lifecycle.pausedBusyNote");
  expect(note?.getAttribute("data-status-tone")).toBe("warning");
  expect(host.textContent).not.toContain("codexVoiceAnalystNotReady");
  expect(host.textContent).not.toContain("phase");
});
