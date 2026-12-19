// @vitest-environment happy-dom
// @vitest-environment-options { "url": "http://localhost:8848/" }

import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";

// The three ways the server refuses access reach the page sounds through the real transport.
const sound = vi.hoisted(() => ({ auth: vi.fn(), open: vi.fn() }));
vi.mock("../features/pageSound/controller", () => ({
  pageSoundRuntime: () => ({ leader: false, needsTest: false }),
  subscribePageSoundRuntime: () => () => {},
  handlePageSoundEvent: () => {},
  handlePageSoundAuthRequired: sound.auth,
  handlePageSoundStreamOpen: sound.open,
}));

import { useGlobalEvents } from "./useGlobalEvents";

class Socket {
  static OPEN = 1;
  static instances: Socket[] = [];
  readyState = 0;
  sent: Array<Record<string, unknown>> = [];
  onopen: (() => void) | null = null;
  onclose: (() => void) | null = null;
  onerror: (() => void) | null = null;
  onmessage: ((event: MessageEvent) => void) | null = null;
  constructor(readonly url: string) {
    Socket.instances.push(this);
  }
  send(value: string) {
    this.sent.push(JSON.parse(value));
  }
  close() {
    this.readyState = 3;
  }
  open() {
    this.readyState = 1;
    this.onopen?.();
  }
  message(value: unknown) {
    this.onmessage?.(new MessageEvent("message", { data: JSON.stringify(value) }));
  }
  globalId() {
    const subscribes = this.sent.filter(
      (packet) => packet.type === "subscribe" && packet.channel === "global",
    );
    return subscribes[subscribes.length - 1]?.id;
  }
}

const refreshGroups = vi.fn<() => void>();
function Probe() {
  useGlobalEvents({ refreshGroups });
  return null;
}

let host: HTMLDivElement;
let root: ReturnType<typeof createRoot>;
const flush = () =>
  act(async () => {
    for (let i = 0; i < 5; i += 1) await Promise.resolve();
  });

beforeEach(async () => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  vi.useFakeTimers();
  vi.stubGlobal("WebSocket", Socket);
  Socket.instances = [];
  sound.auth.mockReset();
  sound.open.mockReset();
  refreshGroups.mockReset();
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
  await act(async () => root.render(<Probe />));
  await flush();
});

afterEach(async () => {
  await act(async () => root.unmount());
  await flush();
  host.remove();
  vi.unstubAllGlobals();
  vi.useRealTimers();
});

it("passes auth_required from a fatal frame, a closed frame and a stream error", async () => {
  let socket = Socket.instances[0];
  socket.open();
  await flush();
  socket.message({ type: "ready", channel: "global", id: socket.globalId() });
  expect(sound.open).toHaveBeenCalled();

  // Without a code, a failure is an ordinary one.
  socket.message({ type: "fatal" });
  expect(sound.auth).not.toHaveBeenCalled();
  await act(async () => vi.advanceTimersByTimeAsync(1000));
  socket = Socket.instances[1];
  socket.open();
  await flush();
  // A ready frame resets the hook's error count, as after any reconnect.
  const ready = () => socket.message({ type: "ready", channel: "global", id: socket.globalId() });
  ready();

  socket.message({
    type: "closed",
    channel: "global",
    id: socket.globalId(),
    code: "auth_required",
  });
  expect(sound.auth).toHaveBeenCalled();

  sound.auth.mockClear();
  await act(async () => vi.advanceTimersByTimeAsync(1000));
  await flush();
  ready();
  socket.message({
    type: "event",
    channel: "global",
    id: socket.globalId(),
    message: {
      event: "error",
      data: { ok: false, error: { code: "auth_required", message: "x" } },
    },
  });
  expect(sound.auth).toHaveBeenCalled();

  sound.auth.mockClear();
  ready();
  socket.message({ type: "fatal", code: "auth_required" });
  expect(sound.auth).toHaveBeenCalled();
});

it("catches up once after a lagged frame and keeps the stream it came on", async () => {
  const socket = Socket.instances[0];
  socket.open();
  await flush();
  socket.message({ type: "ready", channel: "global", id: socket.globalId() });
  refreshGroups.mockClear();

  socket.message({
    type: "event",
    channel: "global",
    id: socket.globalId(),
    message: {
      event: "error",
      data: { ok: false, error: { code: "global_stream_lagged", message: "x" } },
    },
  });
  await flush();
  // happy-dom also runs an on<type> property on dispatch, so the count here is not the
  // browser's; before the catch-up a lag only counted as an error and read nothing.
  expect(refreshGroups).toHaveBeenCalled();
  expect(Socket.instances).toEqual([socket]);
  expect(socket.sent.filter((packet) => packet.type === "subscribe")).toHaveLength(1);
});
