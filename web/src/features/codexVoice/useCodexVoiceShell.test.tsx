// @vitest-environment happy-dom

import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";

const controller = vi.hoisted(() => ({
  analyst: null as { generation: string; group_id?: string } | null,
  owned: false,
  isEngaged: false,
  launchCount: 0,
  call: null as { analyst_generation: string | null } | null,
  canChooseTarget: true,
  syncUnboundAnalyst: vi.fn(async () => undefined),
  start: vi.fn(async () => undefined),
  refresh: vi.fn(async () => undefined),
  disconnect: vi.fn(async () => undefined),
}));

const chetState = vi.hoisted(() => ({
  status: null as {
    generation: string | null;
    preparing: string[];
    queued: string[];
    working: string[];
    history_write_failed: boolean;
    start_problem: null;
    owner_busy: boolean;
  } | null,
  appliedStatusSeq: 0,
}));

vi.mock("./useCodexVoiceSessionController", () => ({
  useCodexVoiceSessionController: () => controller,
}));

vi.mock("./useCodexVoiceAnalystSettings", () => ({
  useCodexVoiceAnalystSettings: () => ({ hasChanges: false }),
}));

// The shell hosts Chet, whose polling would otherwise leave real requests open at teardown.
vi.mock("../chet/useChetConversation", async () => {
  const { chetConversationStub } = await import("../chet/chetTestSupport");
  return {
    useChetConversation: () =>
      chetConversationStub({
        status: chetState.status,
        appliedStatusSeq: chetState.appliedStatusSeq,
      }),
  };
});

import { useCodexVoiceShell } from "./useCodexVoiceShell";
import { useGroupStore, useModalStore } from "../../stores";

describe("useCodexVoiceShell", () => {
  let host: HTMLDivElement;
  let root: ReturnType<typeof createRoot>;

  beforeEach(() => {
    (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
    controller.analyst = null;
    controller.owned = false;
    controller.isEngaged = false;
    controller.launchCount = 0;
    controller.call = null;
    controller.syncUnboundAnalyst.mockClear();
    controller.disconnect.mockReset();
    controller.start.mockClear();
    controller.refresh.mockClear();
    chetState.status = null;
    chetState.appliedStatusSeq = 0;
    useModalStore.setState({ settingsTarget: null });
    host = document.createElement("div");
    document.body.append(host);
    root = createRoot(host);
  });

  afterEach(async () => {
    await act(async () => root.unmount());
    host.remove();
  });

  it("keeps a call when another Group is shown, and opens its messages only on the page that holds it", async () => {
    try {
      useGroupStore.setState({ selectedGroupId: "g1" });
      controller.isEngaged = true;
      controller.owned = true;
      const openMessage = vi.fn();
      const seen: { open?: (groupId: string, eventId: string) => void } = {};
      function Probe() {
        seen.open = useCodexVoiceShell(true, { openMessage }).openCallMessage;
        return null;
      }
      await act(async () => root.render(<Probe />));
      // A message opens in its own Group, whichever Group is shown.
      seen.open?.("g9", "e1");
      expect(openMessage).toHaveBeenCalledWith("g9", "e1");

      await act(async () => useGroupStore.setState({ selectedGroupId: "g2" }));
      await act(async () => root.render(<Probe />));
      expect(controller.disconnect).not.toHaveBeenCalled();

      // Another tab's call has no results on this page to open.
      controller.owned = false;
      await act(async () => root.render(<Probe />));
      expect(seen.open).toBeUndefined();
    } finally {
      useGroupStore.setState({ selectedGroupId: "" });
    }
  });

  it("reads Chet's own snapshot on status reads during a call with no Chet attached", async () => {
    const status = (generation: string | null) => ({
      generation,
      preparing: [],
      queued: [],
      working: [],
      history_write_failed: false,
      start_problem: null,
      owner_busy: false,
    });
    controller.owned = true;
    controller.isEngaged = true;
    controller.call = { analyst_generation: null };
    function Probe() {
      useCodexVoiceShell(true);
      return null;
    }
    // No Chet on either side: nothing to read.
    chetState.status = status(null);
    chetState.appliedStatusSeq = 1;
    await act(async () => root.render(<Probe />));
    expect(controller.syncUnboundAnalyst).not.toHaveBeenCalled();
    // Chet starts during the call: its snapshot is read on the next status read.
    chetState.status = status("chet-1");
    chetState.appliedStatusSeq = 2;
    await act(async () => root.render(<Probe />));
    expect(controller.syncUnboundAnalyst).toHaveBeenCalledTimes(1);
    // Once a request attached Chet to the call, the call's socket carries it.
    controller.call = { analyst_generation: "chet-1" };
    chetState.appliedStatusSeq = 3;
    await act(async () => root.render(<Probe />));
    expect(controller.syncUnboundAnalyst).toHaveBeenCalledTimes(1);
  });

  it("starts voice directly without opening the details surface", async () => {
    function Probe() {
      const voice = useCodexVoiceShell(true);
      return (
        <button type="button" data-open={String(voice.detailsOpen)} onClick={voice.start}>
          start
        </button>
      );
    }

    await act(async () => root.render(<Probe />));
    const button = host.querySelector<HTMLButtonElement>("button");
    await act(async () => button?.click());

    expect(controller.start).toHaveBeenCalledWith();
    expect(button?.dataset.open).toBe("false");
  });
  it("opens the same settings editor from global management without starting a call", async () => {
    let voice!: ReturnType<typeof useCodexVoiceShell>;
    function Probe() {
      voice = useCodexVoiceShell(true);
      return <span>{voice.detailsOpen ? "open" : "closed"}</span>;
    }
    await act(async () => root.render(<Probe />));
    await act(async () => voice.openDetails());
    await act(async () => useModalStore.getState().openCodexVoiceSettings());
    expect(voice.detailsOpen).toBe(true);
    expect(useModalStore.getState().modals.settings).toBe(true);
    expect(useModalStore.getState().settingsTarget).toMatchObject({
      scope: "global",
      tab: "voice",
      voiceSection: "realtime",
      voiceAnalyst: true,
    });
    expect(controller.start).not.toHaveBeenCalled();
    await act(async () => useModalStore.getState().closeModal("settings"));
    expect(voice.detailsOpen).toBe(true);
    await act(async () => voice.closeDetails());
    expect(voice.detailsOpen).toBe(false);
  });

  it("refreshes the foreground controller when Chet starts in the background and retries after transient refresh failure", async () => {
    function Probe() {
      useCodexVoiceShell(true);
      return null;
    }

    // Initial null status (network/before first read) must never trigger refresh.
    await act(async () => root.render(<Probe />));
    expect(controller.refresh).not.toHaveBeenCalled();

    // Background unattended start reports generation "gen-1"; first refresh fails silently (analyst stays null).
    chetState.status = {
      generation: "gen-1",
      preparing: [],
      queued: [],
      working: ["i1"],
      history_write_failed: false,
      start_problem: null,
      owner_busy: false,
    };
    chetState.appliedStatusSeq = 1;
    await act(async () => root.render(<Probe />));
    expect(controller.refresh).toHaveBeenCalledTimes(1);
    expect(controller.refresh).toHaveBeenLastCalledWith(false);

    // Next status tick still sees "gen-1" while controller.analyst is still null: must retry!
    chetState.appliedStatusSeq = 2;
    await act(async () => root.render(<Probe />));
    expect(controller.refresh).toHaveBeenCalledTimes(2);

    // Once controller catches up to "gen-1", further ticks do not refresh again.
    controller.analyst = { generation: "gen-1" };
    chetState.appliedStatusSeq = 3;
    await act(async () => root.render(<Probe />));
    expect(controller.refresh).toHaveBeenCalledTimes(2);

    // Transient /chet/status failure sets status to null: must NOT trigger refresh.
    chetState.status = null;
    chetState.appliedStatusSeq = 4;
    await act(async () => root.render(<Probe />));
    expect(controller.refresh).toHaveBeenCalledTimes(2);

    // owner_busy reporting generation: null must NOT clear analyst; free owner reporting null DOES refresh.
    chetState.status = {
      generation: null,
      preparing: [],
      queued: [],
      working: [],
      history_write_failed: false,
      start_problem: null,
      owner_busy: true,
    };
    chetState.appliedStatusSeq = 5;
    await act(async () => root.render(<Probe />));
    expect(controller.refresh).toHaveBeenCalledTimes(2);

    chetState.status = { ...chetState.status, owner_busy: false };
    chetState.appliedStatusSeq = 6;
    await act(async () => root.render(<Probe />));
    expect(controller.refresh).toHaveBeenCalledTimes(3);
  });
});
