import { afterEach, expect, it, vi } from "vitest";
import { CodexVoiceEventSocket } from "./codexVoiceEventSocket";
import type { CodexVoiceCallInfo } from "../../services/api";

vi.mock("../../services/api", () => ({ getCodexVoiceWebSocketUrl: () => "ws://fixture" }));

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

function openFixture() {
  vi.useFakeTimers();
  vi.stubGlobal("window", globalThis);
  vi.stubGlobal("document", { visibilityState: "hidden" });
  const warn = vi.spyOn(console, "warn").mockImplementation(() => {});
  const socket = {
    onmessage: null as ((event: { data: string }) => void) | null,
    onclose: null as ((event: Partial<CloseEvent>) => void) | null,
    send: vi.fn(),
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
  const failed = vi.fn();
  const ended = vi.fn();
  const onMessage = vi.fn();
  const client = new CodexVoiceEventSocket(
    { generation: "fixture-generation" } as CodexVoiceCallInfo,
    onMessage,
    failed,
    () => false,
    ended,
  );
  const ready = client.connect();
  const message = (value: unknown) => socket.onmessage?.({ data: JSON.stringify(value) });
  message({ type: "ready" });
  return { socket, failed, ended, onMessage, ready, message, warn };
}

it("preserves a server failure on close and records only safe close metadata", async () => {
  const { socket, failed, ended, onMessage, ready, message, warn } = openFixture();
  await ready;
  expect(onMessage).toHaveBeenCalledExactlyOnceWith({ type: "ready" });
  message({ type: "ready" });
  expect(onMessage).toHaveBeenCalledTimes(1);
  message({ type: "error", code: "analyst_disconnected" });
  socket.onclose?.({ code: 1006, reason: "private close reason", wasClean: false });
  expect(failed).toHaveBeenCalledExactlyOnceWith("analyst_disconnected");
  expect(ended).not.toHaveBeenCalled();
  expect(warn).toHaveBeenCalledWith(
    "Codex Voice control connection ended",
    expect.objectContaining({
      generation: "fixture-generation",
      close_code: 1006,
      was_clean: false,
    }),
  );
  expect(JSON.stringify(warn.mock.calls)).not.toContain("private close reason");
  await vi.advanceTimersByTimeAsync(30_000);
  expect(socket.send).not.toHaveBeenCalled();
});

it.each(["call_stopped", "server_shutdown"])(
  "treats a normal %s close as the call ending",
  async (reason) => {
    const { socket, ready, ended, failed } = openFixture();
    await ready;
    socket.onclose?.({ code: 1000, reason, wasClean: true });
    expect(ended).toHaveBeenCalledExactlyOnceWith(reason);
    expect(failed).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(30_000);
    expect(socket.send).not.toHaveBeenCalled();
  },
);
