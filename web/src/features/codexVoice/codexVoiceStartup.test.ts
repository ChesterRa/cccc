import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { useVoicePreferenceRevision } from "../../stores/useVoicePreferenceRevision";
import { CodexVoiceBrowserSession } from "./codexVoiceSession";
import { codexVoiceErrorText } from "./codexVoiceControllerText";
import en from "../../i18n/locales/en/modals.json";
import zh from "../../i18n/locales/zh/modals.json";
import ja from "../../i18n/locales/ja/modals.json";
import type { CodexVoiceCallInfo } from "../../services/api";

const mocks = vi.hoisted(() => ({ start: vi.fn(), stop: vi.fn(), ice: vi.fn() }));
vi.mock("../../services/api", () => ({
  startCodexVoiceCall: mocks.start,
  stopCodexVoiceCall: mocks.stop,
  prepareCodexVoiceNotificationOutput: vi.fn(),
  getCodexVoiceWebSocketUrl: () => "ws://fixture",
}));
vi.mock("./codexVoiceMedia", async (original) => ({
  ...(await original<typeof import("./codexVoiceMedia")>()),
  waitForIceGathering: mocks.ice,
}));

function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((done) => {
    resolve = done;
  });
  return { promise, resolve };
}

function fixture(
  setSinkId = vi.fn(async () => {}),
  entry?: ConstructorParameters<typeof CodexVoiceBrowserSession>[0]["entry"],
) {
  const track = { stop: vi.fn() };
  const stream = { getTracks: () => [track], getAudioTracks: () => [track] };
  const getUserMedia = vi.fn(async () => stream);
  vi.stubGlobal("navigator", { mediaDevices: { getUserMedia } });
  const wire = {
    close: vi.fn(),
    send: vi.fn(),
    onmessage: null as ((event: { data: string }) => void) | null,
    readyState: "connecting",
    bufferedAmount: 0,
  };
  const peer = {
    addTrack: vi.fn(),
    createDataChannel: () => wire,
    createOffer: vi.fn(async () => ({ type: "offer", sdp: "fixture-sdp" })),
    setLocalDescription: vi.fn(async () => {}),
    setRemoteDescription: vi.fn(async () => {}),
    localDescription: { sdp: "fixture-sdp" },
    close: vi.fn(),
    ontrack: null as null | ((event: RTCTrackEvent) => void),
  };
  vi.stubGlobal(
    "RTCPeerConnection",
    class {
      constructor() {
        return peer;
      }
    },
  );
  const audio = { pause: vi.fn(), play: vi.fn(async () => {}), setSinkId, srcObject: null };
  const callbacks = {
    onPhase: vi.fn(),
    onCall: vi.fn(),
    onAnalyst: vi.fn(),
    onUserTranscript: vi.fn(),
    onAssistantTranscript: vi.fn(),
    onAnalystProgress: vi.fn(),
    onAnalystResult: vi.fn(),
    onPlaybackBlocked: vi.fn(),
    onError: vi.fn(),
  };
  const session = new CodexVoiceBrowserSession({
    audio: audio as unknown as HTMLAudioElement,
    preferences: { voice: "cove", inputDeviceId: "", outputDeviceId: "" },
    callbacks,
    entry,
  });
  return { session, audio, callbacks, track, peer, wire, getUserMedia };
}

beforeEach(() => {
  mocks.start.mockReset();
  mocks.stop.mockReset().mockResolvedValue({ ok: true, result: { stopped: true } });
  mocks.ice.mockReset().mockResolvedValue(undefined);
});
afterEach(() => {
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

describe("Voice startup cancellation", () => {
  it("explains the secure browser context requirement before asking for the microphone", async () => {
    vi.stubGlobal("window", { isSecureContext: false });
    const f = fixture();
    await expect(f.session.start()).rejects.toThrow("microphone_secure_context_required");
    expect(f.callbacks.onError).toHaveBeenCalledExactlyOnceWith(
      "microphone_secure_context_required",
    );
    expect(f.getUserMedia).not.toHaveBeenCalled();
    expect(mocks.start).not.toHaveBeenCalled();
  });

  it.each(["assistant", "persona"] as const)(
    "publishes the attached %s call from the real control socket before listening",
    async (mode) => {
      vi.stubGlobal("window", globalThis);
      const socket = {
        onmessage: null as ((event: { data: string }) => void) | null,
        send: vi.fn(),
        close: vi.fn(),
        readyState: 1,
      };
      const opened = vi.fn();
      vi.stubGlobal(
        "WebSocket",
        class {
          static OPEN = 1;
          constructor() {
            opened();
            return socket;
          }
        },
      );
      const call: CodexVoiceCallInfo = {
        generation: "owned-call",
        analyst_generation: mode === "assistant" ? "owned-analyst" : null,
        connected: false,
        mode,
        voice: "cove",
      };
      mocks.start.mockResolvedValue({
        ok: true,
        result: { call, analyst: null, answer_sdp: "fixture-answer" },
      });
      const f = fixture();
      const starting = f.session.start();
      try {
        await vi.waitFor(() => expect(opened).toHaveBeenCalledOnce());
        expect(f.callbacks.onCall).toHaveBeenLastCalledWith(call);
        f.wire.readyState = "open";
        socket.onmessage?.({
          data: JSON.stringify({ type: "ready", call: { ...call, connected: true } }),
        });
        await starting;
        expect(f.callbacks.onPhase).toHaveBeenLastCalledWith("listening");
        expect(f.callbacks.onCall.mock.calls).toEqual([[call], [{ ...call, connected: true }]]);

        // Another generation cannot replace this browser's call identity.
        socket.onmessage?.({
          data: JSON.stringify({ type: "ready", call: { ...call, generation: "foreign-call" } }),
        });
        expect(f.callbacks.onCall).toHaveBeenCalledTimes(2);
        await f.session.stop();
        expect(mocks.stop).toHaveBeenCalledExactlyOnceWith(call.generation);
        socket.onmessage?.({
          data: JSON.stringify({ type: "ready", call: { ...call, connected: true } }),
        });
        expect(f.callbacks.onCall).toHaveBeenLastCalledWith(null);
      } finally {
        await f.session.stop();
      }
    },
  );

  describe("Voice entry target", () => {
    function controlSocket() {
      vi.stubGlobal("window", globalThis);
      const socket = {
        onmessage: null as ((event: { data: string }) => void) | null,
        send: vi.fn(),
        close: vi.fn(),
        readyState: 1,
      };
      vi.stubGlobal(
        "WebSocket",
        class {
          static OPEN = 1;
          constructor() {
            return socket;
          }
        },
      );
      return socket;
    }
    const review = {
      kind: "member" as const,
      group_id: "g1",
      actor_id: "review",
      name: "Review",
      group_title: "Night shift",
    };
    const entryCall = {
      generation: "entry-call",
      connected: false,
      mode: "assistant",
      analyst_generation: null,
      voice: "cove",
      target: review,
      target_revision: 1,
    };
    function entry() {
      return {
        target: review,
        onLog: vi.fn(),
        onSwitchRejected: vi.fn(),
        onSwitchSettled: vi.fn(),
        onSwitchStarted: vi.fn(),
      };
    }
    async function started(callOverrides: Record<string, unknown> = {}) {
      const socket = controlSocket();
      const handlers = entry();
      const f = fixture(undefined, handlers);
      const call = { ...entryCall, ...callOverrides };
      mocks.start.mockResolvedValue({
        ok: true,
        result: { call, analyst: null, answer_sdp: "fixture-answer" },
      });
      const starting = f.session.start();
      await vi.waitFor(() => expect(socket.onmessage).not.toBeNull());
      f.wire.readyState = "open";
      const server = (message: unknown) => socket.onmessage?.({ data: JSON.stringify(message) });
      server({ type: "ready", call: { ...call, connected: true } });
      await starting;
      return { f, socket, server, handlers, call };
    }

    it("starts with its agent and passes the call's own results to the page", async () => {
      const { f, server, handlers } = await started();
      try {
        // Only the identity goes to the host; names are for the page.
        expect(mocks.start).toHaveBeenCalledWith(
          expect.objectContaining({
            target: { kind: "member", group_id: "g1", actor_id: "review" },
          }),
        );
        expect(mocks.start.mock.calls[0][0]).not.toHaveProperty("applicationContext");
        expect(f.callbacks.onError).not.toHaveBeenCalled();
        server({
          type: "relay_outcome",
          recipients: [
            {
              name: "Review",
              state: "recorded",
              asked: "Check the stop errors.",
              group_id: "g1",
              event_id: "e1",
            },
            { name: "Chet", state: "accepted", asked: "Look at the logs." },
            { name: "ops", state: "rejected", asked: "Restart.", group_id: "g1", event_id: "e2" },
            { name: "", state: "recorded", asked: "nameless" },
            { name: "qa", state: "sent", asked: "unknown state" },
          ],
          reason: null,
        });
        server({ type: "relay_outcome", recipients: [], reason: "relay_busy" });
        server({ type: "relay_outcome", recipients: [], reason: null });
        const reply = {
          type: "reply_received",
          reply_id: "r1",
          source: review,
          topic: "Stop errors",
          message: { group_id: "g1", event_id: "e9" },
        };
        server(reply);
        server(reply);
        server({ ...reply, reply_id: "r2", source: { kind: "member", name: "Nobody" } });
        server({ ...reply, reply_id: "r3", source: { kind: "robot", name: "Unknown" } });
        expect(handlers.onLog.mock.calls.map(([logged]) => logged)).toEqual([
          {
            kind: "outcome",
            recipients: [
              {
                name: "Review",
                state: "recorded",
                asked: "Check the stop errors.",
                message: { groupId: "g1", eventId: "e1" },
              },
              { name: "Chet", state: "accepted", asked: "Look at the logs." },
              { name: "ops", state: "rejected", asked: "Restart." },
            ],
          },
          { kind: "outcome", recipients: [], reason: "relay_busy" },
          {
            kind: "reply",
            source: review,
            topic: "Stop errors",
            message: { groupId: "g1", eventId: "e9" },
          },
        ]);
      } finally {
        await f.session.stop();
      }
    });

    it("gives the host each turn's timing and places a switch by its receipt", async () => {
      const { f, socket, server, call, handlers } = await started();
      const emit = (event: unknown) => f.wire.onmessage?.({ data: JSON.stringify(event) });
      const sent = () =>
        socket.send.mock.calls.map(
          ([value]) => JSON.parse(value as string) as Record<string, unknown>,
        );
      try {
        emit({
          type: "turn.created",
          turn: {
            id: "turn_user",
            role: "user",
            start_ms: 800,
            end_ms: 1000,
            transcript: "Amber.",
          },
        });
        emit({
          type: "turn.done",
          turn: { id: "turn_user", role: "user", start_ms: 800, end_ms: 3800 },
        });
        emit({ type: "turn.done", turn: { id: "turn_late", role: "assistant", start_ms: "x" } });
        emit({ type: "turn.delta", turn_id: "turn_late" });
        // A turn's start and an unfinished turn carry no words; a missing or mistyped value is
        // left for the host to judge.
        expect(sent().filter((message) => message.type === "provider_turn")).toEqual([
          {
            type: "provider_turn",
            event: "turn.created",
            turn: { id: "turn_user", role: "user", start_ms: 800, end_ms: 1000 },
          },
          {
            type: "provider_turn",
            event: "turn.done",
            turn: { id: "turn_user", role: "user", start_ms: 800, end_ms: 3800 },
          },
          {
            type: "provider_turn",
            event: "turn.done",
            turn: { id: "turn_late", role: "assistant" },
          },
        ]);

        const switchContext = {
          type: "session.context.append",
          channel: "speakable",
          content: [{ type: "input_text", text: "Current agent: Chet." }],
        };
        const chet = { kind: "chet", name: "Chet" };
        server({ type: "target_switching", request_id: "switch-1", target: chet });
        expect(handlers.onSwitchStarted).toHaveBeenCalledExactlyOnceWith("switch-1", chet);
        server({ type: "provider_command", message: switchContext, switch_request_id: "switch-1" });
        // The request id stays with the page; the provider gets the context alone.
        expect(JSON.parse(f.wire.send.mock.calls.at(-1)?.[0] as string)).toEqual(switchContext);
        emit({ type: "session.context.appended", start_ms: 12200, end_ms: 12400 });
        expect(
          sent()
            .filter((message) => message.context_ack)
            .at(-1)?.context_ack,
        ).toEqual({
          type: "session.context.appended",
          start_ms: 12200,
          end_ms: 12400,
          switch_request_id: "switch-1",
        });
        // Context of the switch's kind waits for the host even after the provider's receipt.
        const update = {
          type: "session.context.append",
          content: [{ type: "input_text", text: "u" }],
        };
        server({ type: "provider_command", message: update });
        const before = f.wire.send.mock.calls.length;
        // A call update carrying the same id is not the switch's answer: the switch stays pending
        // and its context stays held.
        server({
          type: "call_updated",
          request_id: "switch-1",
          call: { ...call, connected: true },
        });
        expect(handlers.onSwitchSettled).not.toHaveBeenCalled();
        expect(f.wire.send.mock.calls.length).toBe(before);
        // An answer without a newer revision settles the click but proves no new agent.
        server({
          type: "target_changed",
          request_id: "switch-1",
          call: { ...call, connected: true },
        });
        expect(handlers.onSwitchSettled).toHaveBeenCalledExactlyOnceWith("switch-1");
        expect(f.wire.send.mock.calls.length).toBe(before);
        server({
          type: "target_changed",
          request_id: "switch-1",
          call: {
            ...call,
            connected: true,
            target: { kind: "chet", name: "Chet" },
            target_revision: 2,
          },
        });
        expect(f.wire.send.mock.calls.length).toBe(before + 1);
        expect(JSON.parse(f.wire.send.mock.calls.at(-1)?.[0] as string)).toEqual(update);
      } finally {
        await f.session.stop();
      }
    });

    it("sends a finished user turn's own words with that turn, and no other turn's", async () => {
      const { f, socket } = await started();
      const emit = (event: unknown) => f.wire.onmessage?.({ data: JSON.stringify(event) });
      const turns = () =>
        socket.send.mock.calls
          .map(([value]) => JSON.parse(value as string) as Record<string, unknown>)
          .filter((message) => message.type === "provider_turn")
          .map((message) => message.turn);
      try {
        emit({ type: "turn.created", turn: { id: "t1", role: "user", transcript: "Run the" } });
        emit({
          type: "turn.done",
          turn: { id: "t1", role: "user", start_ms: 0, end_ms: 900, transcript: "Run the tests." },
        });
        // Without the provider's own id there is nothing to bind the words to.
        emit({ type: "turn.done", turn: { role: "user", transcript: "No id." } });
        emit({ type: "turn.done", turn: { id: "t2", role: "assistant", transcript: "On it." } });
        emit({ type: "turn.done", turn: { id: "t3", role: "user", transcript: 42 } });
        // The limit counts UTF-8 bytes; words over it are left out rather than cut, and marked.
        emit({
          type: "turn.done",
          turn: { id: "t4", role: "user", transcript: "x".repeat(32768) },
        });
        emit({
          type: "turn.done",
          turn: { id: "t5", role: "user", transcript: "x".repeat(32769) },
        });
        emit({
          type: "turn.done",
          turn: { id: "t6", role: "user", transcript: "長".repeat(10923) },
        });
        // A second, different final for the same turn goes as it came; the host refuses both.
        emit({
          type: "turn.done",
          turn: { id: "t1", role: "user", transcript: "Stop the tests." },
        });
        expect(turns()).toEqual([
          { id: "t1", role: "user" },
          { id: "t1", role: "user", start_ms: 0, end_ms: 900, transcript: "Run the tests." },
          { role: "user" },
          { id: "t2", role: "assistant" },
          { id: "t3", role: "user" },
          { id: "t4", role: "user", transcript: "x".repeat(32768) },
          { id: "t5", role: "user", transcript_oversize: true },
          { id: "t6", role: "user", transcript_oversize: true },
          { id: "t1", role: "user", transcript: "Stop the tests." },
        ]);
      } finally {
        await f.session.stop();
      }
    });

    it("sends the call excerpt with a delegation only while Chet is the agent", async () => {
      const { f, socket, server, call } = await started();
      const emit = (event: unknown) => f.wire.onmessage?.({ data: JSON.stringify(event) });
      const events = () =>
        socket.send.mock.calls
          .map(([value]) => JSON.parse(value as string) as Record<string, unknown>)
          .filter((message) => message.type === "provider_event");
      const delegation = (id: string, turn: string) => ({
        type: "delegation.created",
        item: { id, type: "delegation", target: "client", user_bidi_turn_id: turn },
      });
      try {
        emit({ type: "turn.done", turn: { id: "u1", role: "user", transcript: "Run the tests." } });
        emit(delegation("d1", "u1"));
        // A member gets the finished turn's words alone, never the call excerpt.
        expect(events()).toEqual([{ type: "provider_event", event: delegation("d1", "u1") }]);

        server({
          type: "target_changed",
          call: {
            ...call,
            connected: true,
            target: { kind: "chet", name: "Chet" },
            target_revision: 2,
          },
        });
        emit({
          type: "turn.done",
          turn: { id: "u2", role: "user", transcript: "Check the logs." },
        });
        emit(delegation("d2", "u2"));
        const toChet = events().at(-1) as {
          event: unknown;
          context?: { messages: { text: string }[]; truncated: boolean };
        };
        // While Chet is the agent the bounded excerpt goes along; the host decides whether to
        // keep it.
        expect(toChet.event).toEqual(delegation("d2", "u2"));
        expect(toChet.context?.messages.map((message) => message.text)).toEqual([
          "Run the tests.",
          "Check the logs.",
        ]);
        expect(toChet.context?.truncated).toBe(false);
      } finally {
        await f.session.stop();
      }
    });

    it("keeps held context back when a switch's confirmation is invalid", async () => {
      const { f, server, call } = await started();
      const emit = (event: unknown) => f.wire.onmessage?.({ data: JSON.stringify(event) });
      try {
        const switchContext = {
          type: "session.context.append",
          channel: "speakable",
          content: [{ type: "input_text", text: "Current agent: Chet." }],
        };
        server({ type: "provider_command", message: switchContext, switch_request_id: "switch-1" });
        emit({ type: "session.context.appended", start_ms: 12200, end_ms: 12400 });
        const update = {
          type: "session.context.append",
          content: [{ type: "input_text", text: "u" }],
        };
        server({ type: "provider_command", message: update });
        const before = f.wire.send.mock.calls.length;
        // The same revision naming another agent is a broken confirmation: the call fails and
        // what waited never reaches the provider.
        server({
          type: "target_changed",
          request_id: "switch-1",
          call: {
            ...call,
            connected: true,
            target: { kind: "chet", name: "Chet" },
            target_revision: 1,
          },
        });
        await vi.waitFor(() =>
          expect(f.callbacks.onError).toHaveBeenCalledWith("invalid_server_event", undefined),
        );
        expect(f.wire.send.mock.calls.length).toBe(before);
      } finally {
        await f.session.stop();
      }
    });

    it("tells the host once the voice is connected, and passes newer preferences on", async () => {
      const { f, socket, server } = await started();
      try {
        const sent = socket.send.mock.calls.map(([value]) => JSON.parse(value as string));
        expect(sent.filter((message) => message.type === "media_ready")).toHaveLength(1);
        useVoicePreferenceRevision.setState({ latest: -1 });
        server({ type: "preferences_changed", revision: 7 });
        server({ type: "preferences_changed", revision: 3 });
        server({ type: "preferences_changed", revision: "8" });
        expect(useVoicePreferenceRevision.getState().latest).toBe(7);
      } finally {
        await f.session.stop();
      }
    });

    it("shows a switch the host announces as pending until the host answers it", async () => {
      const { f, server, handlers } = await started();
      try {
        const chet = { kind: "chet", name: "Chet" };
        server({ type: "target_switching", request_id: "host-1", target: chet });
        server({ type: "target_switching", request_id: "host-1", target: chet });
        server({ type: "target_switching", request_id: "", target: chet });
        server({ type: "target_switching", request_id: "host-2", target: { kind: "robot" } });
        expect(handlers.onSwitchStarted).toHaveBeenCalledExactlyOnceWith("host-1", chet);
        server({ type: "target_rejected", request_id: "host-1", reason: "target_switch_busy" });
        expect(handlers.onSwitchRejected).toHaveBeenCalledExactlyOnceWith(
          "host-1",
          "target_switch_busy",
        );
        expect(handlers.onLog).toHaveBeenLastCalledWith({
          kind: "switch_failed",
          target: chet,
          reason: "target_switch_busy",
        });
      } finally {
        await f.session.stop();
      }
    });

    it("passes a switch notice and a refusal tied to that switch to the page", async () => {
      const { f, server, handlers } = await started();
      try {
        const refused = {
          name: "Review",
          state: "rejected",
          asked: "Check it.",
          reason: "turn_spans_switch",
        };
        server({ type: "switch_notice", reason: "turn_spans_switch", target_revision: 2 });
        server({ type: "switch_notice", reason: "relay_busy", target_revision: 2 });
        server({ type: "switch_notice", reason: "turn_spans_switch", target_revision: -1 });
        server({
          type: "relay_outcome",
          recipients: [refused],
          reason: "turn_spans_switch",
          target_revision: 2,
        });
        expect(handlers.onLog.mock.calls.map(([logged]) => logged)).toEqual([
          { kind: "switch_notice", revision: 2 },
          { kind: "outcome", recipients: [refused], reason: "turn_spans_switch", revision: 2 },
        ]);
      } finally {
        await f.session.stop();
      }
    });

    it.each([
      ["another agent", { target: { kind: "chet", name: "Chet" } }],
      ["no confirmed agent", { target: undefined, target_revision: undefined }],
      ["a persona call", { mode: "persona" }],
    ])("refuses a call that comes back with %s, and releases it", async (_label, overrides) => {
      controlSocket();
      const f = fixture(undefined, entry());
      mocks.start.mockResolvedValue({
        ok: true,
        result: {
          call: { ...entryCall, ...overrides },
          analyst: null,
          answer_sdp: "fixture-answer",
        },
      });
      await expect(f.session.start()).rejects.toThrow("invalid_server_event");
      expect(f.callbacks.onError).toHaveBeenCalledWith("invalid_server_event");
      expect(mocks.stop).toHaveBeenCalledWith("entry-call");
    });

    it("switches only when the host confirms, and never back to an older revision", async () => {
      const { f, socket, server, handlers, call } = await started();
      try {
        const nightDev = { kind: "member" as const, group_id: "g2", actor_id: "dev", name: "Dev" };
        const requestId = f.session.switchTarget(nightDev);
        expect(requestId).toBeTruthy();
        expect(JSON.parse(socket.send.mock.calls.at(-1)![0])).toEqual({
          type: "switch_target",
          target: { kind: "member", group_id: "g2", actor_id: "dev" },
          request_id: requestId,
        });
        f.callbacks.onCall.mockClear();

        // A newer switch to Chet lands first, at a newer revision than the click's answer.
        server({
          type: "target_changed",
          call: {
            ...call,
            connected: true,
            target: { kind: "chet", name: "Chet" },
            target_revision: 3,
          },
        });
        server({
          type: "target_changed",
          request_id: requestId,
          call: { ...call, connected: true, target: nightDev, target_revision: 2 },
        });
        expect(f.callbacks.onCall).toHaveBeenCalledTimes(1);
        expect(f.callbacks.onCall).toHaveBeenLastCalledWith(
          expect.objectContaining({ target: { kind: "chet", name: "Chet" }, target_revision: 3 }),
        );
        // The click is settled even though the newer switch covers it.
        expect(handlers.onSwitchSettled).toHaveBeenCalledExactlyOnceWith(requestId);
        expect(handlers.onLog.mock.calls.map(([logged]) => logged)).toEqual([
          { kind: "switched", target: { kind: "chet", name: "Chet" } },
        ]);

        // Chet attaches later in the same call: the call updates without another switch line.
        server({
          type: "call_updated",
          analyst: {
            generation: "chet-1",
            tui_ready: true,
            phase: "ready",
            last_result: "",
            warning: "",
          },
          call: {
            ...call,
            connected: true,
            analyst_generation: "chet-1",
            target: { kind: "chet", name: "Chet" },
            target_revision: 3,
          },
        });
        expect(f.callbacks.onCall).toHaveBeenLastCalledWith(
          expect.objectContaining({ analyst_generation: "chet-1", target_revision: 3 }),
        );
        expect(handlers.onLog).toHaveBeenCalledTimes(1);
        expect(f.callbacks.onAnalyst).toHaveBeenLastCalledWith(
          expect.objectContaining({ generation: "chet-1" }),
        );
        // Stopping Chet detaches it: its work leaves the call, which keeps its agent and line.
        server({
          type: "call_updated",
          call: {
            ...call,
            connected: true,
            analyst_generation: null,
            target: { kind: "chet", name: "Chet" },
            target_revision: 3,
          },
        });
        expect(f.callbacks.onCall).toHaveBeenLastCalledWith(
          expect.objectContaining({
            analyst_generation: null,
            connected: true,
            target: { kind: "chet", name: "Chet" },
          }),
        );
        expect(f.callbacks.onAnalyst).toHaveBeenLastCalledWith(null);
        expect(handlers.onLog).toHaveBeenCalledTimes(1);
        expect(f.callbacks.onError).not.toHaveBeenCalled();
        // Another call's update changes nothing.
        server({
          type: "call_updated",
          call: { ...call, generation: "other", target_revision: 9 },
        });
        expect(f.callbacks.onCall).toHaveBeenCalledTimes(3);
      } finally {
        await f.session.stop();
      }
    });

    it.each([
      ["not connected", { connected: false }],
      ["without its agent", { target: undefined }],
      ["with another agent at the same revision", { target: { kind: "chet", name: "Chet" } }],
      ["with a negative revision", { target_revision: -1 }],
    ])("refuses an attachment %s", async (_label, overrides) => {
      const socket = controlSocket();
      const f = fixture(undefined, entry());
      mocks.start.mockResolvedValue({
        ok: true,
        result: { call: entryCall, analyst: null, answer_sdp: "fixture-answer" },
      });
      const starting = f.session.start();
      await vi.waitFor(() => expect(socket.onmessage).not.toBeNull());
      f.wire.readyState = "open";
      socket.onmessage?.({
        data: JSON.stringify({
          type: "ready",
          call: { ...entryCall, connected: true, ...overrides },
        }),
      });
      // The refused attachment ends the start and releases the call.
      await starting;
      expect(f.callbacks.onError).toHaveBeenCalledWith("invalid_server_event", undefined);
      expect(f.callbacks.onPhase).not.toHaveBeenCalledWith("listening");
      expect(mocks.stop).toHaveBeenCalledWith("entry-call");
    });

    it("refuses an update that changes the agent without a new revision", async () => {
      const { f, server, call } = await started();
      try {
        server({
          type: "call_updated",
          call: {
            ...call,
            connected: true,
            target: { kind: "chet", name: "Chet" },
            target_revision: 1,
          },
        });
        await vi.waitFor(() =>
          expect(f.callbacks.onError).toHaveBeenCalledWith("invalid_server_event", undefined),
        );
      } finally {
        await f.session.stop();
      }
    });

    it("refuses a confirmed call that is not a connected assistant call", async () => {
      const { f, server, call } = await started();
      try {
        server({
          type: "target_changed",
          call: { ...call, connected: true, mode: "persona", target_revision: 2 },
        });
        await vi.waitFor(() =>
          expect(f.callbacks.onError).toHaveBeenCalledWith("invalid_server_event", undefined),
        );
      } finally {
        await f.session.stop();
      }
    });

    it("takes the global Chet's snapshot only while no Chet is attached to the call", async () => {
      const { f, server, call } = await started();
      try {
        const chet = {
          generation: "chet-global",
          tui_ready: true,
          phase: "ready" as const,
          last_result: "",
          warning: "",
        };
        expect(f.session.adoptUnboundAnalyst(chet)).toBe(true);
        expect(f.callbacks.onAnalyst).toHaveBeenLastCalledWith(chet);
        // Once a request attaches Chet, the call's own socket carries it.
        server({
          type: "call_updated",
          call: { ...call, connected: true, analyst_generation: "chet-call" },
        });
        f.callbacks.onAnalyst.mockClear();
        expect(f.session.adoptUnboundAnalyst(chet)).toBe(false);
        expect(f.callbacks.onAnalyst).not.toHaveBeenCalled();
      } finally {
        await f.session.stop();
      }
    });

    it("reports only this page's refused switches", async () => {
      const { f, server, handlers } = await started();
      try {
        const nightDev = { kind: "member" as const, group_id: "g2", actor_id: "dev", name: "Dev" };
        const requestId = f.session.switchTarget(nightDev)!;
        server({ type: "target_rejected", request_id: "other", reason: "target_unknown" });
        expect(handlers.onSwitchRejected).not.toHaveBeenCalled();
        server({ type: "target_rejected", request_id: requestId, reason: "Target_Unavailable" });
        expect(handlers.onSwitchRejected).toHaveBeenCalledExactlyOnceWith(
          requestId,
          "target_unavailable",
        );
        expect(handlers.onLog).toHaveBeenLastCalledWith({
          kind: "switch_failed",
          target: nightDev,
          reason: "target_unavailable",
        });
      } finally {
        await f.session.stop();
      }
    });
  });

  it.each([
    "codex_voice_setup_failed",
    "codex_voice_analyst_start_failed",
    "codex_voice_analyst_start_timeout",
    "codex_voice_recording_busy",
    "codex_voice_dictation_busy",
    "codex_voice_recording_failed",
    "codex_voice_realtime_auth_failed",
    "codex_voice_realtime_timeout",
    "codex_voice_realtime_connection_failed",
    "codex_voice_realtime_rate_limited",
    "codex_voice_realtime_rejected",
    "codex_voice_realtime_failed",
  ])("preserves %s for localized feedback and releases media without retry", async (code) => {
    mocks.start.mockResolvedValue({
      ok: false,
      error: { code, message: "private upstream detail", details: { stage: "realtime" } },
    });
    const f = fixture();
    await expect(f.session.start()).rejects.toThrow(code);
    expect(f.callbacks.onError).toHaveBeenCalledExactlyOnceWith(code);
    expect(f.track.stop).toHaveBeenCalledOnce();
    expect(f.peer.close).toHaveBeenCalledOnce();
    expect(mocks.start).toHaveBeenCalledOnce();
    expect(mocks.stop).not.toHaveBeenCalled();
    for (const locale of [en, zh, ja]) {
      const messages = locale.codexVoiceErrors as Record<string, string>;
      const text = codexVoiceErrorText(
        (key) => messages[key.replace("codexVoiceErrors.", "")],
        code,
      );
      expect(text).toBeTruthy();
      expect(text).not.toBe(messages.unknown);
      expect(text).not.toContain("private upstream detail");
    }
  });

  it("passes on the owners whose process records block the start", async () => {
    mocks.start.mockResolvedValue({
      ok: false,
      error: {
        code: "codex_voice_recovery_pending",
        message: "Previous process recovery is not yet confirmed.",
        details: { retryable: true, recovery_owners: ["web", "daemon", "other"] },
      },
    });
    const f = fixture();
    await expect(f.session.start()).rejects.toThrow("codex_voice_recovery_pending");
    expect(f.callbacks.onError).toHaveBeenCalledExactlyOnceWith(
      "codex_voice_recovery_pending",
      undefined,
      ["daemon", "web"],
    );
  });

  it("does not request the microphone after stopping during speaker setup", async () => {
    const speaker = deferred<void>();
    const f = fixture(vi.fn(() => speaker.promise));
    const starting = f.session.start();
    await f.session.stop();
    speaker.resolve();
    await starting;
    expect(f.getUserMedia).not.toHaveBeenCalled();
    expect(mocks.start).not.toHaveBeenCalled();
  });

  it("does not start a provider call after stopping during ICE gathering", async () => {
    const ice = deferred<void>();
    mocks.ice.mockReturnValue(ice.promise);
    mocks.start.mockResolvedValue({ ok: false, error: { code: "unexpected_start" } });
    const f = fixture();
    const starting = f.session.start().catch(() => {});
    await vi.waitFor(() => expect(mocks.ice).toHaveBeenCalledOnce());
    await f.session.stop();
    ice.resolve();
    await starting;
    expect(mocks.start).not.toHaveBeenCalled();
    expect(f.callbacks.onPhase).toHaveBeenLastCalledWith("idle");
  });

  it("still reports a real startup failure and releases acquired media", async () => {
    mocks.ice.mockRejectedValue(new Error("ICE failed"));
    const f = fixture();
    await expect(f.session.start()).rejects.toThrow("ICE failed");
    expect(f.callbacks.onError).toHaveBeenCalledOnce();
    expect(f.callbacks.onPhase).toHaveBeenLastCalledWith("failed");
    expect(f.track.stop).toHaveBeenCalledOnce();
    expect(f.peer.close).toHaveBeenCalledOnce();
    expect(mocks.start).not.toHaveBeenCalled();
  });

  it("settles a cancelled startup quietly when an old asynchronous stage rejects", async () => {
    let rejectIce!: (error: Error) => void;
    mocks.ice.mockReturnValue(
      new Promise<void>((_resolve, reject) => {
        rejectIce = reject;
      }),
    );
    const f = fixture();
    const starting = f.session.start();
    await vi.waitFor(() => expect(mocks.ice).toHaveBeenCalledOnce());
    await f.session.stop();
    rejectIce(new Error("late ICE failure"));
    await expect(starting).resolves.toBeUndefined();
    expect(f.callbacks.onError).not.toHaveBeenCalled();
    expect(f.callbacks.onPhase).toHaveBeenLastCalledWith("idle");
  });

  it("does not publish a playback failure after the call was stopped", async () => {
    let rejectPlay!: (error: Error) => void;
    const f = fixture();
    f.audio.play.mockImplementation(
      () =>
        new Promise<void>((_resolve, reject) => {
          rejectPlay = reject;
        }),
    );
    const playing = f.session.resumeAudio();
    await f.session.stop();
    rejectPlay(new Error("late playback failure"));
    await playing;
    expect(f.callbacks.onPlaybackBlocked.mock.calls).toEqual([[false]]);
  });

  it("releases the exact generation returned after stop even if HTTP abort loses the race", async () => {
    const response = deferred<unknown>();
    mocks.start.mockReturnValue(response.promise);
    const f = fixture();
    const starting = f.session.start();
    await vi.waitFor(() => expect(mocks.start).toHaveBeenCalledOnce());
    await f.session.stop();
    response.resolve({ ok: true, result: { call: { generation: "cancelled-generation" } } });
    await starting;
    expect(mocks.stop).toHaveBeenCalledExactlyOnceWith("cancelled-generation");
    expect(f.callbacks.onCall.mock.calls).toEqual([[null]]);
  });

  it("ignores a queued remote track after the call has stopped", async () => {
    const ice = deferred<void>();
    mocks.ice.mockReturnValue(ice.promise);
    const f = fixture();
    const starting = f.session.start().catch(() => {});
    await vi.waitFor(() => expect(mocks.ice).toHaveBeenCalledOnce());
    const ontrack = f.peer.ontrack;
    await f.session.stop();
    ontrack?.({ streams: [{}] } as RTCTrackEvent);
    ice.resolve();
    await starting;
    expect(f.audio.srcObject).toBeNull();
    expect(f.audio.play).not.toHaveBeenCalled();
  });
});
