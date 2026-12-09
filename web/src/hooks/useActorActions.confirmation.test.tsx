// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";
import * as api from "../services/api";
import { useGroupStore, useUIStore } from "../stores";
import { finishWorkspaceNavigation, useWorkspaceNavigation } from "../stores/workspaceNavigation";
import { useActorActions } from "./useActorActions";
import { i18nReady } from "../i18n";
import type { Actor } from "../types";

const actor: Actor = { id: "claude", title: "Claude", runtime: "claude", running: false };
let root: Root;
let host: HTMLDivElement;
let actions: ReturnType<typeof useActorActions>;
let originalGroup: ReturnType<typeof useGroupStore.getState>;
let originalUI: ReturnType<typeof useUIStore.getState>;

beforeEach(async () => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  await i18nReady;
  originalGroup = useGroupStore.getState();
  originalUI = useUIStore.getState();
  useGroupStore.setState({ selectedGroupId: "g", actors: [actor], groups: [{ group_id: "g" }] });
  useUIStore.setState({
    terminalReveal: null,
    terminalRevealNonce: 0,
    actorBusy: {},
    chatSessions: {},
    notice: null,
  });
  vi.spyOn(api, "fetchActors").mockResolvedValue({ ok: true, result: { actors: [actor] } });
  vi.spyOn(api, "fetchGroups").mockResolvedValue({
    ok: true,
    result: { groups: [{ group_id: "g" }, { group_id: "other" }] },
  });
  vi.spyOn(api, "startActor").mockResolvedValue({ ok: true, result: {} });
  vi.spyOn(api, "restartActor").mockResolvedValue({ ok: true, result: {} });
  host = document.createElement("div");
  root = createRoot(host);
  function Probe() {
    actions = useActorActions("g");
    return null;
  }
  await act(async () => root.render(<Probe />));
});

afterEach(async () => {
  await act(async () => root.unmount());
  useUIStore.getState().dismissNotice();
  useUIStore.getState().dismissError();
  useGroupStore.setState(originalGroup, true);
  useUIStore.setState(originalUI, true);
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
  vi.useRealTimers();
});

it.each(["start", "restart"] as const)(
  "selects the Actor terminal route when %s awaits confirmation",
  async (action) => {
    vi.mocked(action === "start" ? api.startActor : api.restartActor).mockResolvedValue({
      ok: true,
      result: { runtime_confirmation_required: true },
    });
    vi.mocked(api.fetchActors).mockResolvedValue({
      ok: true,
      result: {
        actors: [
          { ...actor, running: true, runner_effective: "pty", runtime_state_source: "terminal" },
        ],
      },
    });
    await act(async () =>
      action === "start" ? actions.toggleActorEnabled(actor) : actions.relaunchActor(actor),
    );
    // The terminal's own notice says what to do; no pop-up repeats it.
    expect(useUIStore.getState().terminalReveal).toMatchObject({ groupId: "g", actorId: actor.id });
    expect(useUIStore.getState().chatSessions.g.workView).toBe("terminals");
    expect(useUIStore.getState().notice).toBeNull();
    expect(useUIStore.getState().actorBusy).toEqual({});
    expect(useGroupStore.getState().actors[0].runtime_state_source).toBe("terminal");
  },
);

it("recognizes the refreshed Actor flag when the action response omits it", async () => {
  vi.mocked(api.fetchActors).mockResolvedValue({
    ok: true,
    result: { actors: [{ ...actor, running: true, runtime_confirmation_required: true }] },
  });
  await act(async () => actions.toggleActorEnabled(actor));
  expect(useUIStore.getState().terminalReveal?.actorId).toBe(actor.id);
  expect(useUIStore.getState().notice).toBeNull();
});

it("keeps ordinary success and errors on their existing paths", async () => {
  await act(async () => actions.toggleActorEnabled(actor));
  expect(useUIStore.getState().terminalReveal).toBeNull();
  expect(useUIStore.getState().notice).toBeNull();
  vi.mocked(api.startActor).mockResolvedValue({
    ok: false,
    error: { code: "failed", message: "Fixture launch failed" },
  });
  await act(async () => actions.toggleActorEnabled(actor));
  expect(useUIStore.getState().errorMsg).toBe("failed: Fixture launch failed");
  expect(useUIStore.getState().notice).toBeNull();
  expect(useUIStore.getState().actorBusy).toEqual({});
});

it("offers the terminal after the user opens another pane, and withdraws it once answered", async () => {
  vi.mocked(api.fetchActors).mockResolvedValue({
    ok: true,
    result: { actors: [{ ...actor, running: true, runtime_confirmation_required: true }] },
  });
  vi.mocked(api.startActor).mockImplementation(async () => {
    useUIStore.getState().revealTerminal("g", "another-actor");
    return { ok: true, result: { runtime_confirmation_required: true } };
  });
  await act(async () => actions.toggleActorEnabled(actor));
  expect(useUIStore.getState().terminalReveal?.actorId).toBe("another-actor");
  const notice = useUIStore.getState().notice!;
  expect(notice.message).toBe("Claude is waiting for your confirmation in its terminal.");
  expect(notice.actionLabel).toBe("Open confirmation terminal");
  // As the pop-up does: run the action, then close.
  await act(async () => notice.onAction!());
  useUIStore.getState().dismissNotice();
  expect(useUIStore.getState().terminalReveal?.actorId).toBe(actor.id);

  // Answered in the terminal, the Actor no longer waits and the offer goes with it.
  useUIStore.getState().setGroupWorkView("g", "messages");
  await act(async () => actions.toggleActorEnabled(actor));
  const again = useUIStore.getState().notice!;
  expect(again).not.toBe(notice);
  expect(again.onAction).toBeTypeOf("function");
  vi.mocked(api.fetchActors).mockResolvedValue({
    ok: true,
    result: { actors: [{ ...actor, running: true, runtime_confirmation_required: false }] },
  });
  await act(async () => useGroupStore.getState().refreshActors("g"));
  expect(useUIStore.getState().notice).toBeNull();
});

it("only names the Group and Actor when the user has moved to another Group", async () => {
  vi.mocked(api.startActor).mockImplementation(async () => {
    useGroupStore.getState().setSelectedGroupId("other");
    return { ok: true, result: { runtime_confirmation_required: true } };
  });
  await act(async () => actions.toggleActorEnabled(actor));
  expect(useGroupStore.getState().selectedGroupId).toBe("other");
  expect(useUIStore.getState().terminalReveal).toBeNull();
  const notice = useUIStore.getState().notice!;
  expect(notice.message).toBe("g / claude is waiting for your confirmation in its terminal.");
  expect(notice.onAction).toBeUndefined();
});

it.each(["view", "page", "pane"] as const)(
  "offers the confirmation terminal after the user switches %s",
  async (change) => {
    if (change !== "view") useUIStore.getState().setGroupWorkView("g", "terminals");
    vi.mocked(api.startActor).mockImplementation(async () => {
      const ui = useUIStore.getState();
      if (change === "view") ui.setGroupWorkView("g", "terminals");
      if (change === "page") ui.setGroupTerminalPage("g", 1);
      if (change === "pane") {
        ui.revealTerminal("g", "another-actor");
        ui.clearTerminalReveal(useUIStore.getState().terminalRevealNonce);
      }
      return { ok: true, result: { runtime_confirmation_required: true } };
    });
    await act(async () => actions.toggleActorEnabled(actor));
    const ui = useUIStore.getState();
    expect(ui.terminalReveal).toBeNull();
    expect(ui.chatSessions.g.workView).toBe("terminals");
    expect(ui.chatSessions.g.terminalPage).toBe(change === "page" ? 1 : 0);
    expect(ui.notice?.actionLabel).toBe("Open confirmation terminal");
    await act(async () => ui.notice!.onAction!());
    expect(useUIStore.getState().terminalReveal?.actorId).toBe(actor.id);
  },
);

it("offers the terminal instead of opening it if the user moves while navigation waits", async () => {
  const originalNavigation = useWorkspaceNavigation.getState();
  useWorkspaceNavigation.setState({ owners: new Set([Symbol("fixture edit")]), pending: null });
  vi.mocked(api.startActor).mockResolvedValue({
    ok: true,
    result: { runtime_confirmation_required: true },
  });
  try {
    await act(async () => actions.toggleActorEnabled(actor));
    expect(useWorkspaceNavigation.getState().pending).not.toBeNull();
    await act(async () => {
      useUIStore.getState().setGroupWorkView("g", "terminals");
      finishWorkspaceNavigation(true);
    });
    expect(useUIStore.getState().terminalReveal).toBeNull();
    expect(useUIStore.getState().notice?.onAction).toBeTypeOf("function");
  } finally {
    useWorkspaceNavigation.setState(originalNavigation, true);
  }
});

it("leaves the mobile files view on screen when confirmation arrives late", async () => {
  useUIStore.setState({ isSmallScreen: true });
  vi.mocked(api.startActor).mockImplementation(async () => {
    useUIStore.getState().setChatMobileSurface("g", "files");
    return { ok: true, result: { runtime_confirmation_required: true } };
  });
  await act(async () => actions.toggleActorEnabled(actor));
  const ui = useUIStore.getState();
  expect(ui.chatSessions.g.mobileSurface).toBe("files");
  expect(ui.terminalReveal).toBeNull();
  expect(ui.notice?.actionLabel).toBe("Open confirmation terminal");
});

it.each(["start", "restart"] as const)(
  "preserves a %s failure while revealing restored confirmation",
  async (action) => {
    vi.mocked(action === "start" ? api.startActor : api.restartActor).mockResolvedValue({
      ok: false,
      error: { code: "rollback_failed", message: "Fixture persistence failure" },
    });
    vi.mocked(api.fetchActors).mockResolvedValue({
      ok: true,
      result: { actors: [{ ...actor, running: true, runtime_confirmation_required: true }] },
    });
    await act(async () =>
      action === "start" ? actions.toggleActorEnabled(actor) : actions.relaunchActor(actor),
    );
    expect(useUIStore.getState().errorMsg).toBe("rollback_failed: Fixture persistence failure");
    expect(useUIStore.getState().terminalReveal?.actorId).toBe(actor.id);
    expect(useGroupStore.getState().actors[0].runtime_confirmation_required).toBe(true);
    expect(useUIStore.getState().actorBusy).toEqual({});
  },
);

it("maps shutdown_in_progress on actor actions to localized guidance with original code", async () => {
  vi.mocked(api.startActor).mockResolvedValue({
    ok: false,
    error: { code: "shutdown_in_progress", message: "a daemon shutdown has already been selected" },
  });
  await act(async () => actions.toggleActorEnabled(actor));
  expect(useUIStore.getState().errorMsg).toBe(
    "CCCC is restarting or stopping. Try again in a moment (shutdown_in_progress).",
  );
});
