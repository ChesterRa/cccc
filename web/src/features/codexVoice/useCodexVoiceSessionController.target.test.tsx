// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";
import type { VoiceTarget, VoiceTargetView } from "../../services/api/codexVoice";
import { CHET_TARGET, useVoiceTargetStore } from "../../stores/useVoiceTargetStore";
import { VOICE_CALL_LOG_LIMIT, type VoiceCallLogEntry } from "./voiceCallLog";

type Entry = {
  target: VoiceTarget;
  onLog: (entry: VoiceCallLogEntry) => void;
  onSwitchRejected: (requestId: string, reason: string) => void;
  onSwitchSettled: (requestId: string) => void;
};
type SessionArgs = {
  entry?: Entry;
  callbacks: {
    onCall: (call: unknown) => void;
    onConversation: (turns: unknown[]) => void;
    onError: (code: string) => void;
    onPhase: (phase: string) => void;
  };
};
const fixture = vi.hoisted(() => ({
  sessions: [] as SessionArgs[],
  switches: [] as VoiceTargetView[],
  nextRequestId: "req-1" as string | null,
  adopted: [] as unknown[],
  socketCancels: 0,
  startError: null as Error | null,
}));
vi.mock("react-i18next", () => ({ useTranslation: () => ({ t: (key: string) => key }) }));
const active = vi.hoisted(() => ({
  fetch: vi.fn(() => new Promise(() => undefined)),
  cancel: vi.fn(),
}));
vi.mock("../../services/api", () => ({
  fetchActiveCodexVoiceCall: active.fetch,
  fetchVoiceTargets: vi.fn(() => new Promise(() => undefined)),
  stopCodexVoiceCall: vi.fn(),
  cancelCodexVoiceAnalyst: active.cancel,
  resetCodexVoiceAnalyst: vi.fn(),
}));
vi.mock("./codexVoiceSession", () => ({
  CodexVoiceBrowserSession: class {
    constructor(args: SessionArgs) {
      fixture.sessions.push(args);
    }
    async start() {
      if (fixture.startError) throw fixture.startError;
    }
    async stop() {}
    audioPreferences() {
      return null;
    }
    updateAnalystSnapshot() {}
    cancelInvestigation() {
      fixture.socketCancels += 1;
      return true;
    }
    adoptUnboundAnalyst(analyst: unknown) {
      fixture.adopted.push(analyst);
      return true;
    }
    switchTarget(target: VoiceTargetView) {
      fixture.switches.push(target);
      return fixture.nextRequestId;
    }
  },
}));

import {
  useCodexVoiceSessionController,
  type CodexVoiceSessionController,
} from "./useCodexVoiceSessionController";

const review: VoiceTargetView = {
  kind: "member",
  group_id: "g_sample",
  actor_id: "review",
  name: "审查",
  group_title: "样例组",
  runtime: "codex",
};
const releaseDev: VoiceTargetView = {
  kind: "member",
  group_id: "g_release",
  actor_id: "dev",
  name: "开发",
  group_title: "发布组",
  runtime: "claude",
};

beforeEach(() => {
  localStorage.clear();
  useVoiceTargetStore.setState({
    idle: CHET_TARGET,
    roster: null,
    rosterFailed: false,
    idleReset: null,
  });
  fixture.nextRequestId = "req-1";
});

afterEach(() => {
  fixture.sessions.length = 0;
  fixture.switches.length = 0;
  fixture.adopted.length = 0;
  fixture.socketCancels = 0;
  fixture.startError = null;
});

async function mount() {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  const holder: { controller?: CodexVoiceSessionController } = {};
  function Host() {
    holder.controller = useCodexVoiceSessionController(true);
    return <audio ref={holder.controller.audioRef} />;
  }
  const host = document.createElement("div");
  document.body.appendChild(host);
  const root = createRoot(host);
  await act(async () => root.render(<Host />));
  return {
    controller: () => holder.controller!,
    unmount: async () => {
      await act(async () => root.unmount());
      host.remove();
    },
  };
}

const call = (target: VoiceTargetView, revision: number) => ({
  generation: "call-1",
  analyst_generation: null,
  mode: "assistant",
  voice: "fixture",
  connected: true,
  target,
  target_revision: revision,
});

it("starts with the agent this browser chose last, and Chet's console can ask for Chet", async () => {
  useVoiceTargetStore.getState().choose(review);
  const first = await mount();
  expect(first.controller().target).toEqual(review);
  await act(async () => first.controller().start());
  expect(fixture.sessions[0].entry?.target).toEqual(review);
  await first.unmount();

  const second = await mount();
  await act(async () => second.controller().start(CHET_TARGET));
  expect(fixture.sessions[1].entry?.target).toEqual(CHET_TARGET);
  await second.unmount();
});

it("shows the agent the host confirmed once the call exists", async () => {
  const view = await mount();
  await act(async () => view.controller().start());
  await act(async () => fixture.sessions[0].callbacks.onCall(call(releaseDev, 2)));
  expect(view.controller().target).toEqual(releaseDev);
  // A switch is the host's to confirm; the idle choice for the next call stays as it was.
  expect(useVoiceTargetStore.getState().idle).toEqual(CHET_TARGET);
  await view.unmount();
});

it("sends a switch during this page's call to the host and shows it pending until it settles", async () => {
  const view = await mount();
  await act(async () => view.controller().start());
  await act(async () =>
    fixture.sessions[0].callbacks.onCall(call(CHET_TARGET as VoiceTargetView, 1)),
  );
  await act(async () => view.controller().switchTarget(review));
  expect(fixture.switches).toEqual([review]);
  expect(view.controller().switching).toEqual({ requestId: "req-1", target: review });
  expect(view.controller().target).toEqual(CHET_TARGET);

  await act(async () => fixture.sessions[0].entry!.onSwitchSettled("req-1"));
  expect(view.controller().switching).toBeNull();

  fixture.nextRequestId = "req-2";
  await act(async () => view.controller().switchTarget(releaseDev));
  await act(async () => fixture.sessions[0].entry!.onSwitchRejected("req-other", "unknown"));
  expect(view.controller().switching?.requestId).toBe("req-2");
  await act(async () => fixture.sessions[0].entry!.onSwitchRejected("req-2", "target_unavailable"));
  expect(view.controller().switching).toBeNull();
  await view.unmount();
});

it("says so when a switch cannot be sent, and keeps the call's agent", async () => {
  const view = await mount();
  await act(async () => view.controller().start());
  await act(async () =>
    fixture.sessions[0].callbacks.onCall(call(CHET_TARGET as VoiceTargetView, 1)),
  );
  fixture.nextRequestId = null;
  await act(async () => view.controller().switchTarget(review));
  expect(view.controller().switching).toBeNull();
  expect(view.controller().error).toBe("codexVoiceErrors.event_stream_disconnected");
  await view.unmount();
});

it("with no call, a choice only sets who the next call starts with", async () => {
  const view = await mount();
  await act(async () => view.controller().switchTarget(review));
  expect(fixture.sessions).toHaveLength(0);
  expect(fixture.switches).toHaveLength(0);
  expect(view.controller().target).toEqual(review);
  expect(useVoiceTargetStore.getState().idle).toEqual(review);
  await view.unmount();
});

it("keeps only the latest entries of a call's log, and a new call starts empty", async () => {
  const view = await mount();
  await act(async () => view.controller().start());
  const entry = fixture.sessions[0].entry!;
  await act(async () => {
    for (let index = 0; index < VOICE_CALL_LOG_LIMIT + 2; index++)
      entry.onLog({ kind: "outcome", recipients: [], reason: `r${index}` });
  });
  const log = view.controller().callLog;
  expect(log).toHaveLength(VOICE_CALL_LOG_LIMIT);
  expect(log.at(-1)).toEqual({
    kind: "outcome",
    recipients: [],
    reason: `r${VOICE_CALL_LOG_LIMIT + 1}`,
  });
  await view.unmount();
});

it("lets the agent be chosen before a call, or during this page's settled call only", async () => {
  const view = await mount();
  expect(view.controller().canChooseTarget).toBe(true);
  await act(async () => view.controller().start());
  const callbacks = fixture.sessions[0].callbacks;
  await act(async () => callbacks.onPhase("connecting"));
  expect(view.controller().canChooseTarget).toBe(false);
  await act(async () => {
    callbacks.onPhase("listening");
    callbacks.onCall(call(CHET_TARGET as VoiceTargetView, 1));
  });
  expect(view.controller().canChooseTarget).toBe(true);
  await act(async () => view.controller().switchTarget(review));
  expect(view.controller().canChooseTarget).toBe(false);
  await act(async () => fixture.sessions[0].entry!.onSwitchSettled("req-1"));
  expect(view.controller().canChooseTarget).toBe(true);
  await act(async () => callbacks.onPhase("stopping"));
  expect(view.controller().canChooseTarget).toBe(false);
  await view.unmount();
});

it("reads the global Chet's snapshot for a call with no Chet attached, and only then", async () => {
  const chet = { generation: "chet-global", phase: "needs_attention" };
  const view = await mount();
  await act(async () => view.controller().start());
  const callbacks = fixture.sessions[0].callbacks;
  await act(async () => callbacks.onCall(call(review, 1)));
  active.fetch.mockResolvedValueOnce({ ok: true, result: { analyst: chet } } as never);
  await act(async () => view.controller().syncUnboundAnalyst());
  expect(fixture.adopted).toEqual([chet]);
  // Once a request attached Chet to the call, its socket carries Chet; nothing is read here.
  await act(async () => callbacks.onCall({ ...call(review, 1), analyst_generation: "chet-call" }));
  const reads = active.fetch.mock.calls.length;
  await act(async () => view.controller().syncUnboundAnalyst());
  expect(active.fetch.mock.calls.length).toBe(reads);
  await view.unmount();
});

it("cancels Chet's work through the call only when Chet is attached to it", async () => {
  const working = {
    generation: "chet-1",
    tui_ready: true,
    phase: "working",
    last_result: "",
    warning: "",
  };
  const view = await mount();
  await act(async () => view.controller().start());
  const callbacks = fixture.sessions[0].callbacks as unknown as {
    onCall: (call: unknown) => void;
    onAnalyst: (analyst: unknown) => void;
  };
  await act(async () => {
    callbacks.onCall(call(review, 1));
    callbacks.onAnalyst(working);
  });
  active.cancel.mockResolvedValue({ ok: true, result: { cancelled: true } });
  await act(async () => {
    await view.controller().cancelInvestigation();
  });
  // The call started with a member carries no Chet: Chet's own control cancels it.
  expect(active.cancel).toHaveBeenCalledWith("chet-1");
  expect(fixture.socketCancels).toBe(0);

  await act(async () => callbacks.onCall({ ...call(review, 1), analyst_generation: "chet-1" }));
  active.cancel.mockClear();
  await act(async () => {
    await view.controller().cancelInvestigation();
  });
  expect(fixture.socketCancels).toBe(1);
  expect(active.cancel).not.toHaveBeenCalled();
  await view.unmount();
});

it("drops a Chet read that returns after a control was accepted, and reads nothing for a trial", async () => {
  const pending = {
    generation: "chet-1",
    phase: "needs_attention",
    tui_ready: true,
    last_result: "",
    warning: "",
  };
  const handled = { ...pending, phase: "ready" };
  const view = await mount();
  await act(async () => view.controller().start());
  await act(async () => fixture.sessions[0].callbacks.onCall(call(review, 1)));
  let answer: (value: unknown) => void = () => undefined;
  active.fetch.mockReturnValueOnce(new Promise((resolve) => (answer = resolve)) as never);
  let reading: Promise<void> = Promise.resolve();
  await act(async () => {
    reading = view.controller().syncUnboundAnalyst();
  });
  // The user approves while the read is out; the accepted control is newer than the read.
  await act(async () => view.controller().updateAnalystSnapshot(handled as never, true));
  await act(async () => {
    answer({ ok: true, result: { analyst: pending } });
    await reading;
  });
  expect(fixture.adopted).toEqual([]);
  await view.unmount();
});

it("keeps the last call's log and transcript when the next call fails before it starts", async () => {
  const view = await mount();
  await act(async () => view.controller().start());
  const first = fixture.sessions[0];
  const turn = { id: "u1", role: "user", text: "上一通说的话" };
  await act(async () => {
    first.callbacks.onCall(call(CHET_TARGET as VoiceTargetView, 1));
    first.entry!.onLog({ kind: "outcome", recipients: [], reason: "first" });
    first.callbacks.onConversation([turn]);
    first.callbacks.onCall(null);
  });
  expect(view.controller().callLog).toHaveLength(1);

  // The microphone is refused before the host gives a call.
  fixture.startError = new Error("microphone_permission_denied");
  await act(async () => view.controller().start());
  expect(view.controller().callLog).toHaveLength(1);
  expect(view.controller().conversation).toEqual([turn]);

  // A call that does start replaces the record once the host confirms it.
  fixture.startError = null;
  await act(async () => view.controller().start());
  expect(view.controller().callLog).toHaveLength(1);
  await act(async () =>
    fixture.sessions[2].callbacks.onCall(call(CHET_TARGET as VoiceTargetView, 1)),
  );
  expect(view.controller().callLog).toEqual([]);
  expect(view.controller().conversation).toEqual([]);
  await view.unmount();
});
