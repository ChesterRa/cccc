// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";
import type { CodexVoiceSessionController } from "../codexVoice/useCodexVoiceSessionController";
import { chetConversationStub } from "./chetTestSupport";
import { ChetActionBar, ChetHeadActions } from "./ChetHeadActions";
import type { ChetConversation } from "./useChetConversation";
import type { ChetStatus } from "../../services/api/chet";

vi.mock("react-i18next", () => ({ useTranslation: () => ({ t: (key: string) => key }) }));

let host: HTMLDivElement;
let root: Root;
beforeEach(() => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
});
afterEach(async () => {
  await act(async () => root.unmount());
  document.body.innerHTML = "";
  vi.unstubAllGlobals();
});

function controller(overrides: Partial<CodexVoiceSessionController> = {}) {
  return {
    analyst: { generation: "g1", tui_ready: true, phase: "ready", last_result: "", warning: "" },
    analystWorking: false,
    isEngaged: false,
    cancelInvestigation: vi.fn(async () => true),
    startNewAnalyst: vi.fn(async () => true),
    ...overrides,
  } as unknown as CodexVoiceSessionController;
}

const runningStatus = (restartRequired = false): ChetStatus => ({
  generation: "g1",
  preparing: [],
  queued: [],
  working: [],
  history_write_failed: false,
  start_problem: null,
  owner_busy: false,
  manually_stopped: false,
  restart_required: restartRequired,
});

async function openMenu(voice: CodexVoiceSessionController, chet: ChetConversation) {
  await act(async () => root.render(<ChetHeadActions controller={voice} chet={chet} />));
  const trigger = host.querySelector<HTMLButtonElement>(
    'button[aria-label="actors:actorControls"]',
  );
  if (!trigger) throw new Error("menu trigger missing");
  await act(async () => {
    trigger.dispatchEvent(new MouseEvent("pointerdown", { bubbles: true }));
    trigger.click();
  });
  const item = (name: string) =>
    document.querySelector<HTMLButtonElement>(`[data-chet-menu="${name}"]`);
  return { item, trigger };
}

it("restarts the running Chet after the user agrees, and asks again before dropping its work", async () => {
  const chet = chetConversationStub({ lifecycle: "running", status: runningStatus() });
  const confirm = vi.fn((_text?: string) => true);
  vi.stubGlobal("confirm", confirm);
  const { item } = await openMenu(
    controller({
      analystWorking: true,
      analyst: {
        generation: "g1",
        tui_ready: true,
        phase: "working",
        last_result: "",
        warning: "",
      },
    } as never),
    chet,
  );
  await act(async () => item("restart")!.click());
  expect(confirm.mock.calls.map(([text]) => text)).toEqual([
    "chet.restartConfirm",
    "codexVoiceAnalystSettingsDiscardConfirm",
  ]);
  expect(chet.restartChet).toHaveBeenCalledWith(true, expect.any(Function));
});

it("does not restart when the user declines", async () => {
  const chet = chetConversationStub({ lifecycle: "running", status: runningStatus() });
  vi.stubGlobal(
    "confirm",
    vi.fn(() => false),
  );
  const { item } = await openMenu(controller(), chet);
  await act(async () => item("restart")!.click());
  expect(chet.restartChet).not.toHaveBeenCalled();
});

it("offers no new session while saved settings wait for a restart, and says why", async () => {
  const chet = chetConversationStub({ lifecycle: "running", status: runningStatus(true) });
  const { item } = await openMenu(controller(), chet);
  expect(item("new-session")?.disabled).toBe(true);
  expect(item("new-session")?.title).toBe("modals:chet.edit.restartRequired");
  expect(item("restart")?.disabled).toBe(false);
});

it("leaves restart and new session to the call while one holds Chet", async () => {
  const chet = chetConversationStub({ lifecycle: "running", status: runningStatus() });
  const { item } = await openMenu(controller({ isEngaged: true }), chet);
  for (const name of ["new-session", "restart"]) {
    expect(item(name)?.disabled).toBe(true);
    expect(item(name)?.title).toBe("modals:chet.callHoldsChet");
  }
});

it("groups session actions together and stops Chet without cancelling a single task", async () => {
  const voice = controller({ analystWorking: true });
  const running = chetConversationStub({ lifecycle: "running", status: runningStatus() });
  const { item, trigger } = await openMenu(voice, running);
  expect(trigger.textContent).toContain("modals:chet.lifecycle.actions");
  expect(host.querySelector("[data-chet-stop]")).toBeNull();
  expect(
    [...document.querySelectorAll("[data-chet-menu]")].map((el) =>
      el.getAttribute("data-chet-menu"),
    ),
  ).toEqual(["new-session", "restart", "stop"]);
  expect(item("stop")?.textContent).toBe("modals:chet.lifecycle.stop");
  await act(async () => item("stop")!.click());
  expect(running.stopChet).toHaveBeenCalledOnce();
  expect(voice.cancelInvestigation).not.toHaveBeenCalled();
  expect(running.restartChet).not.toHaveBeenCalled();
});

it("keeps Actions disabled while status is uncertain and retries an unconfirmed stop directly", async () => {
  const voice = controller({ analystWorking: true });
  const held = chetConversationStub({ lifecycle: "busy", settledLifecycle: "running" });
  await act(async () => root.render(<ChetHeadActions controller={voice} chet={held} />));
  const trigger = host.querySelector<HTMLButtonElement>(
    'button[aria-label="actors:actorControls"]',
  );
  expect(trigger?.disabled).toBe(true);
  const pending = chetConversationStub({ lifecycle: "stop_pending" });
  await act(async () => root.render(<ChetHeadActions controller={voice} chet={pending} />));
  expect(host.querySelector('button[aria-label="actors:actorControls"]')).toBeNull();
  const retry = host.querySelector<HTMLButtonElement>("[data-chet-stop]")!;
  expect(retry.textContent).toContain("modals:chet.lifecycle.retryStop");
  await act(async () => retry.click());
  expect(pending.stopChet).toHaveBeenCalledOnce();
  expect(voice.cancelInvestigation).not.toHaveBeenCalled();
});

it("offers no new session while Chet works, which the session would refuse", async () => {
  const chet = chetConversationStub({ lifecycle: "running", status: runningStatus() });
  const { item } = await openMenu(controller({ analystWorking: true }), chet);
  expect(item("new-session")?.disabled).toBe(true);
  expect(item("new-session")?.title).toBe("modals:chet.newSessionWorking");
  expect(item("cancel-work")).toBeNull();
});

it("keeps the last Launch key in the title bar, unusable, while a start is under way", async () => {
  const chet = chetConversationStub({
    lifecycle: "busy",
    settledLifecycle: "stopped",
    lifecycleAction: "start",
  });
  await act(async () =>
    root.render(<ChetHeadActions controller={controller({ analyst: null })} chet={chet} />),
  );
  const start = host.querySelectorAll<HTMLButtonElement>("[data-chet-start]");
  expect(start).toHaveLength(1);
  expect(start[0]?.disabled).toBe(true);
  expect(host.querySelector("[data-chet-stop]")).toBeNull();
});

it("keeps the full member order and sends each desktop action only to its own handler", async () => {
  const voice = controller();
  const chet = chetConversationStub({ lifecycle: "running", status: runningStatus() });
  const interrupt = vi.fn();
  const edit = vi.fn();
  const confirm = vi.fn(() => false);
  vi.stubGlobal("confirm", confirm);
  await act(async () =>
    root.render(
      <ChetActionBar controller={voice} chet={chet} interrupt={interrupt} onEdit={edit} />,
    ),
  );
  const buttons = [...host.querySelectorAll<HTMLButtonElement>("[data-chet-actions] button")];
  expect(buttons.map((b) => b.textContent)).toEqual([
    "modals:chet.lifecycle.stop",
    "⌃C",
    "actors:relaunch",
    "actors:newSession",
    "common:edit",
  ]);
  const [stop, signal, restart, fresh, settings] = buttons;
  await act(async () => signal!.click());
  expect(interrupt).toHaveBeenCalledOnce();
  expect(voice.cancelInvestigation).not.toHaveBeenCalled();
  expect(chet.stopChet).not.toHaveBeenCalled();
  await act(async () => {
    restart!.click();
    fresh!.click();
  });
  expect(chet.restartChet).not.toHaveBeenCalled();
  expect(voice.startNewAnalyst).not.toHaveBeenCalled();
  confirm.mockReturnValue(true);
  await act(async () => {
    restart!.click();
    fresh!.click();
    settings!.click();
    stop!.click();
  });
  expect(chet.restartChet).toHaveBeenCalledWith(false, expect.any(Function));
  expect(voice.startNewAnalyst).toHaveBeenCalledOnce();
  expect(edit).toHaveBeenCalledOnce();
  expect(chet.stopChet).toHaveBeenCalledOnce();
  expect(voice.cancelInvestigation).not.toHaveBeenCalled();
});

it("keeps desktop actions subject to the same busy, call, work and restart restrictions", async () => {
  const render = async (voice: CodexVoiceSessionController, chet: ChetConversation) => {
    await act(async () =>
      root.render(<ChetActionBar controller={voice} chet={chet} onEdit={vi.fn()} />),
    );
    return [...host.querySelectorAll<HTMLButtonElement>("button")]
      .filter((b) => !b.disabled)
      .map((b) => b.textContent);
  };
  const running = chetConversationStub({ lifecycle: "running", status: runningStatus() });
  const edit = "common:edit";
  const stop = "modals:chet.lifecycle.stop";
  expect(
    await render(controller(), { ...running, lifecycle: "busy", settledLifecycle: "running" }),
  ).toEqual([edit]);
  expect(await render(controller({ isEngaged: true }), running)).toEqual([stop, edit]);
  expect(await render(controller({ analystWorking: true }), running)).toEqual([
    stop,
    "actors:relaunch",
    edit,
  ]);
  expect(await render(controller(), { ...running, status: runningStatus(true) })).toEqual([
    stop,
    "actors:relaunch",
    edit,
  ]);
  for (const lifecycle of ["not_started", "stopped"] as const) {
    expect(await render(controller(), chetConversationStub({ lifecycle }))).toEqual([
      "actors:launch",
      edit,
    ]);
  }
  expect(await render(controller(), { ...running, lifecycle: "stop_pending" })).toEqual([
    "modals:chet.lifecycle.retryStop",
    edit,
  ]);
  expect(await render(controller(), { ...running, lifecycleAction: "stop" })).toEqual([edit]);
});
