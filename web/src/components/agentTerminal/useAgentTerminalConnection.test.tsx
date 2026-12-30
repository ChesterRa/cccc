// @vitest-environment happy-dom
import { act, useState } from "react";
import { createRoot } from "react-dom/client";
import { expect, it, vi } from "vite-plus/test";
import type { Terminal } from "@xterm/xterm";
import { TERMINAL_FRAME_WRITABLE } from "../../utils/terminalConnection";
import { useAgentTerminalConnection } from "./useAgentTerminalConnection";
import {
  beginFrameAccess,
  endFrameAccess,
  pauseFrameAccess,
  resumeFrameAccess,
} from "../../features/connect/frameAccess";

it("does not take over or resize a read-only attachment and limits explicit takeover to one attempt", async () => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  vi.useFakeTimers();
  const sockets: FakeSocket[] = [];
  class FakeSocket {
    static OPEN = 1;
    static CONNECTING = 0;
    readyState = 0;
    onopen?: () => void;
    onclose?: (event: { code: number }) => void;
    onmessage?: (event: { data: string | ArrayBuffer }) => void;
    sent: Uint8Array[] = [];
    constructor(public url: string) {
      sockets.push(this);
    }
    send(frame: Uint8Array) {
      this.sent.push(frame);
    }
    close() {
      this.readyState = 3;
    }
    attach(writable: boolean) {
      this.readyState = 1;
      this.onopen?.();
      this.onmessage?.({
        data: JSON.stringify({
          type: "terminal.attach",
          ok: true,
          result: { replay_cursor: 0, replay_end_cursor: 0, terminal_writable: writable },
        }),
      });
    }
  }
  vi.stubGlobal("WebSocket", FakeSocket);
  let input: (value: string) => void = () => {};
  let resize: (size: { cols: number; rows: number }) => void = () => {};
  const terminalRef = {
    current: {
      cols: 80,
      rows: 24,
      reset: vi.fn(),
      write: (_data: unknown, done?: () => void) => done?.(),
      onData: (cb: typeof input) => {
        input = cb;
        return { dispose: vi.fn() };
      },
      onResize: (cb: typeof resize) => {
        resize = cb;
        return { dispose: vi.fn() };
      },
    } as unknown as Terminal,
  };
  let controls: ReturnType<typeof useAgentTerminalConnection>;
  const fitBeforeAttach = vi.fn();
  function Probe({ visible = true }: { visible?: boolean }) {
    const [reconnectTrigger, setReconnectTrigger] = useState(0);
    controls = useAgentTerminalConnection({
      activated: true,
      isVisible: visible,
      isRunning: true,
      isHeadless: false,
      groupId: "g1",
      actorId: "a",
      actorRuntime: "codex",
      canControl: true,
      termEpoch: 0,
      reconnectTrigger,
      setReconnectTrigger,
      terminalRef,
      fitBeforeAttach,
      inspectActorTail: false,
      takeoverOnAttach: false,
      setTerminalSignal: vi.fn(),
      clearTerminalSignal: vi.fn(),
    });
    return null;
  }
  const host = document.createElement("div");
  document.body.appendChild(host);
  const root = createRoot(host);
  try {
    await act(async () => root.render(<Probe />));
    expect(controls!.canSendInput()).toBe(false);
    expect(new URL(sockets[0].url).searchParams.get("takeover")).toBeNull();
    await act(async () => sockets[0].attach(false));
    expect(controls!.canSendInput()).toBe(false);
    resize({ cols: 90, rows: 30 });
    input("blocked");
    controls!.sendInterrupt();
    expect(sockets[0].sent).toHaveLength(0);
    await act(async () => controls!.requestTakeover());
    expect(sockets[0].readyState).toBe(3);
    expect(new URL(sockets[1].url).searchParams.get("takeover")).toBe("true");
    const canSendInput = controls!.canSendInput;
    await act(async () => {
      sockets[1].attach(true);
      // The gesture callback must see the grant before React renders new state.
      expect(canSendInput()).toBe(true);
    });
    await act(async () => vi.advanceTimersByTime(150));
    expect(controls!.terminalReady).toBe(true);
    expect(controls!.canSendInput()).toBe(true);
    expect(sockets[1].sent.some((frame) => frame[0] === 50)).toBe(true);
    input("allowed");
    expect(sockets[1].sent.some((frame) => frame[0] === 48)).toBe(true);
    await act(async () => root.render(<Probe visible={false} />));
    const hiddenFrameCount = sockets[1].sent.length;
    const fitCount = fitBeforeAttach.mock.calls.length;
    expect(sockets).toHaveLength(2);
    expect(sockets[1].readyState).toBe(1);
    expect(controls!.canSendInput()).toBe(false);
    input("hidden input");
    resize({ cols: 10, rows: 2 });
    controls!.sendInterrupt();
    await act(async () => controls!.requestTakeover());
    expect(sockets).toHaveLength(2);
    expect(sockets[1].sent).toHaveLength(hiddenFrameCount);
    await act(async () => {
      sockets[1].readyState = 3;
      expect(controls!.canSendInput()).toBe(false);
      sockets[1].onclose?.({ code: 1006 });
    });
    await act(async () => vi.advanceTimersByTime(1000));
    expect(new URL(sockets[2].url).searchParams.get("takeover")).toBeNull();
    expect(new URL(sockets[2].url).searchParams.get("cols")).toBeNull();
    expect(new URL(sockets[2].url).searchParams.get("rows")).toBeNull();
    const resetCount = vi.mocked(terminalRef.current.reset).mock.calls.length;
    await act(async () => sockets[2].attach(true));
    expect(terminalRef.current.reset).toHaveBeenCalledTimes(resetCount);
    expect(controls!.terminalReady).toBe(true);
    expect(sockets[2].sent.some((frame) => frame[0] === 50)).toBe(false);
    expect(fitBeforeAttach).toHaveBeenCalledTimes(fitCount);
    // A hidden view observes writer loss without reclaiming it on return.
    await act(async () =>
      sockets[2].onmessage?.({
        data: new TextEncoder().encode('6{"terminal_writable":false}').buffer,
      }),
    );
    await act(async () => root.render(<Probe />));
    expect(sockets).toHaveLength(3);
    expect(controls!.canSendInput()).toBe(false);
    await act(async () =>
      sockets[2].onmessage?.({
        data: new TextEncoder().encode('6{"terminal_writable":true}').buffer,
      }),
    );
    expect(controls!.canSendInput()).toBe(true);

    // Another window changes the PTY size and relinquishes control while this
    // retained terminal is hidden. Its local dimensions never change.
    await act(async () => root.render(<Probe visible={false} />));
    const retained = sockets[2];
    const resizeFrames = () => retained.sent.filter((frame) => frame[0] === 50);
    const beforeHiddenGrant = resizeFrames().length;
    for (const writable of [false, true]) {
      await act(async () =>
        retained.onmessage?.({
          data: new TextEncoder().encode(`6{"terminal_writable":${writable}}`).buffer,
        }),
      );
    }
    expect(resizeFrames()).toHaveLength(beforeHiddenGrant);
    expect(controls!.canSendInput()).toBe(false);
    await act(async () => root.render(<Probe />));
    expect(sockets).toHaveLength(3);
    expect(controls!.canSendInput()).toBe(true);
    expect(resizeFrames()).toHaveLength(beforeHiddenGrant + 1);
    expect(JSON.parse(new TextDecoder().decode(resizeFrames().at(-1)!.slice(1)))).toEqual({
      cols: 80,
      rows: 24,
    });
    // Ordinary rerenders are not resize requests.
    await act(async () => root.render(<Probe />));
    expect(resizeFrames()).toHaveLength(beforeHiddenGrant + 1);

    await act(async () => root.render(<Probe visible={false} />));
    fitBeforeAttach.mockImplementationOnce(() => {
      Object.assign(terminalRef.current, { cols: 100, rows: 30 });
      resize({ cols: 100, rows: 30 });
    });
    await act(async () => root.render(<Probe />));
    // A changed fit already emits the resize; do not send a second repaint. The
    // fit's resize reaches the PTY once its size has settled.
    expect(resizeFrames()).toHaveLength(beforeHiddenGrant + 1);
    await act(async () => vi.advanceTimersByTime(150));
    expect(resizeFrames()).toHaveLength(beforeHiddenGrant + 2);
    await act(async () => vi.advanceTimersByTime(1000));
    expect(resizeFrames()).toHaveLength(beforeHiddenGrant + 2);
    expect(JSON.parse(new TextDecoder().decode(resizeFrames().at(-1)!.slice(1)))).toEqual({
      cols: 100,
      rows: 30,
    });
    await act(async () => root.render(<Probe visible={false} />));
    retained.readyState = 3;
    await act(async () => root.render(<Probe />));
    expect(resizeFrames()).toHaveLength(beforeHiddenGrant + 2);
  } finally {
    await act(async () => root.unmount());
    host.remove();
    vi.unstubAllGlobals();
    vi.useRealTimers();
  }
});

it("resizes an explicitly supported read-only task viewer without enabling input or takeover", async () => {
  vi.useFakeTimers();
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  const sockets: FakeSocket[] = [];
  class FakeSocket {
    static OPEN = 1;
    static CONNECTING = 0;
    readyState = 0;
    onopen?: () => void;
    onmessage?: (event: { data: string }) => void;
    sent: Uint8Array[] = [];
    constructor(public url: string) {
      sockets.push(this);
    }
    send(frame: Uint8Array) {
      if (this.readyState !== FakeSocket.OPEN) throw new Error("WebSocket is not open");
      this.sent.push(frame);
    }
    close() {
      this.readyState = 3;
    }
  }
  vi.stubGlobal("WebSocket", FakeSocket);
  let resize: (size: { cols: number; rows: number }) => void = () => {};
  const onData = vi.fn();
  const terminalRef = {
    current: {
      cols: 80,
      rows: 24,
      reset: vi.fn(),
      write: (_data: unknown, done?: () => void) => done?.(),
      onData,
      onResize: (callback: typeof resize) => {
        resize = callback;
        return { dispose: vi.fn() };
      },
    } as unknown as Terminal,
  };
  let controls: ReturnType<typeof useAgentTerminalConnection>;
  const noop = vi.fn();
  function Probe({ visible = true }: { visible?: boolean }) {
    const [reconnectTrigger, setReconnectTrigger] = useState(0);
    controls = useAgentTerminalConnection({
      activated: true,
      isVisible: visible,
      isRunning: true,
      isHeadless: false,
      groupId: "g1",
      actorId: "task1",
      actorRuntime: "codex",
      canControl: false,
      resizeReadOnly: true,
      termEpoch: 0,
      reconnectTrigger,
      setReconnectTrigger,
      terminalRef,
      inspectActorTail: false,
      setTerminalSignal: noop,
      clearTerminalSignal: noop,
    });
    return null;
  }
  const host = document.createElement("div");
  const root = createRoot(host);
  try {
    await act(async () => root.render(<Probe />));
    const query = new URL(sockets[0].url).searchParams;
    expect(query.get("mode")).toBe("viewer");
    expect(query.get("takeover")).toBeNull();
    expect(query.get("cols")).toBe("80");
    await act(async () => {
      sockets[0].readyState = 1;
      sockets[0].onopen?.();
      sockets[0].onmessage?.({
        data: JSON.stringify({
          type: "terminal.attach",
          ok: true,
          result: { terminal_writable: false, replay_cursor: 0, replay_end_cursor: 0 },
        }),
      });
    });
    resize({ cols: 50, rows: 12 });
    await act(async () => vi.advanceTimersByTimeAsync(150));
    expect(sockets[0].sent.at(-1)?.[0]).toBe(50);
    expect(controls!.canSendInput()).toBe(false);
    expect(onData).not.toHaveBeenCalled();
    controls!.sendInterrupt();
    expect(sockets[0].sent.every((frame) => frame[0] !== 48)).toBe(true);
    await act(async () => root.render(<Probe visible={false} />));
    const before = sockets[0].sent.length;
    resize({ cols: 40, rows: 10 });
    await act(async () => vi.advanceTimersByTimeAsync(150));
    expect(sockets[0].sent).toHaveLength(before);
  } finally {
    await act(async () => root.unmount());
    vi.unstubAllGlobals();
    vi.useRealTimers();
  }
});

it("closes a terminal while the embedded frame is paused and reconnects only after recovery", async () => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  vi.useFakeTimers();
  const sockets: FakeSocket[] = [];
  class FakeSocket {
    static OPEN = 1;
    static CONNECTING = 0;
    readyState = 0;
    onopen?: () => void;
    onclose?: (event: { code: number }) => void;
    onmessage?: (event: { data: string }) => void;
    constructor(_url: string) {
      sockets.push(this);
    }
    send() {}
    close() {
      this.readyState = 3;
    }
  }
  vi.stubGlobal("WebSocket", FakeSocket);
  const terminalRef = {
    current: {
      cols: 80,
      rows: 24,
      reset: vi.fn(),
      write: (_data: unknown, done?: () => void) => done?.(),
      onData: () => ({ dispose() {} }),
      onResize: () => ({ dispose() {} }),
    } as unknown as Terminal,
  };
  let controls: ReturnType<typeof useAgentTerminalConnection>;
  function Probe() {
    const [reconnectTrigger, setReconnectTrigger] = useState(0);
    controls = useAgentTerminalConnection({
      activated: true,
      isRunning: true,
      isHeadless: false,
      groupId: "g1",
      actorId: "a",
      actorRuntime: "codex",
      canControl: true,
      termEpoch: 0,
      reconnectTrigger,
      setReconnectTrigger,
      terminalRef,
      inspectActorTail: false,
      takeoverOnAttach: false,
      setTerminalSignal: vi.fn(),
      clearTerminalSignal: vi.fn(),
    });
    return null;
  }
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  try {
    beginFrameAccess(new Date(Date.now() + 120000).toISOString());
    await act(async () => root.render(<Probe />));
    expect(sockets).toHaveLength(1);
    await act(async () => {
      sockets[0].readyState = 1;
      sockets[0].onopen?.();
      sockets[0].onmessage?.({
        data: JSON.stringify({
          type: "terminal.attach",
          ok: true,
          result: { terminal_writable: true, replay_cursor: 0, replay_end_cursor: 0 },
        }),
      });
    });
    expect(controls!.canSendInput()).toBe(true);
    await act(async () => pauseFrameAccess());
    expect(sockets[0].readyState).toBe(3);
    expect(controls!.canSendInput()).toBe(false);
    await act(async () => vi.advanceTimersByTimeAsync(30000));
    expect(sockets).toHaveLength(1);
    await act(async () => resumeFrameAccess(new Date(Date.now() + 120000).toISOString()));
    expect(sockets).toHaveLength(2);
  } finally {
    await act(async () => root.unmount());
    endFrameAccess();
    host.remove();
    vi.unstubAllGlobals();
    vi.useRealTimers();
  }
});

async function mountSizeProbe(fitBeforeAttach?: () => void) {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  vi.useFakeTimers();
  const sockets: SizeSocket[] = [];
  class SizeSocket {
    static OPEN = 1;
    static CONNECTING = 0;
    readyState = 0;
    onopen?: () => void;
    onclose?: (event: { code: number }) => void;
    onmessage?: (event: { data: string | ArrayBuffer }) => void;
    sent: Uint8Array[] = [];
    constructor(public url: string) {
      sockets.push(this);
    }
    send(frame: Uint8Array) {
      this.sent.push(frame);
    }
    close() {
      this.readyState = 3;
    }
    attach(writable: boolean, sizeUpdates = true) {
      this.readyState = 1;
      this.onopen?.();
      this.onmessage?.({
        data: JSON.stringify({
          type: "terminal.attach",
          ok: true,
          result: {
            replay_cursor: 0,
            replay_end_cursor: 0,
            terminal_writable: writable,
            ...(sizeUpdates ? { terminal_size_updates: true } : {}),
          },
        }),
      });
    }
    writable(value: boolean) {
      this.onmessage?.({
        data: new Uint8Array([
          54,
          ...new TextEncoder().encode(JSON.stringify({ terminal_writable: value })),
        ]).buffer,
      });
    }
    ptySize(cols: number, rows: number) {
      const body = new TextEncoder().encode(JSON.stringify({ cols, rows }));
      const frame = new Uint8Array(body.length + 1);
      frame[0] = 50;
      frame.set(body, 1);
      this.onmessage?.({ data: frame.buffer });
    }
  }
  vi.stubGlobal("WebSocket", SizeSocket);
  const terminal = {
    cols: 68,
    rows: 22,
    reset: vi.fn(),
    write: (_data: unknown, done?: () => void) => done?.(),
    resize: vi.fn((cols: number, rows: number) => {
      terminal.cols = cols;
      terminal.rows = rows;
    }),
    onData: () => ({ dispose: vi.fn() }),
    onResize: () => ({ dispose: vi.fn() }),
  };
  const terminalRef = { current: terminal as unknown as Terminal };
  const followSizeRef = { current: null as { cols: number; rows: number } | null };
  function Probe() {
    const [reconnectTrigger, setReconnectTrigger] = useState(0);
    useAgentTerminalConnection({
      activated: true,
      isVisible: true,
      isRunning: true,
      isHeadless: false,
      groupId: "g1",
      actorId: "a",
      actorRuntime: "codex",
      canControl: true,
      termEpoch: 0,
      reconnectTrigger,
      setReconnectTrigger,
      terminalRef,
      followSizeRef,
      fitBeforeAttach,
      inspectActorTail: false,
      takeoverOnAttach: false,
      setTerminalSignal: vi.fn(),
      clearTerminalSignal: vi.fn(),
    });
    return null;
  }
  const host = document.createElement("div");
  document.body.appendChild(host);
  const root = createRoot(host);
  await act(async () => root.render(<Probe />));
  const unmount = () => {
    act(() => root.unmount());
    host.remove();
    vi.unstubAllGlobals();
    vi.useRealTimers();
  };
  const resizeFrames = (socket: SizeSocket) => socket.sent.filter((frame) => frame[0] === 50);
  return { sockets, terminal, followSizeRef, resizeFrames, unmount };
}

it("shows a non-writing window at the PTY's size and redraws it from a fresh snapshot", async () => {
  const { sockets, terminal, followSizeRef, resizeFrames, unmount } = await mountSizeProbe();
  try {
    // Another window writes; this one only watches.
    await act(async () => sockets[0].attach(false));
    await act(async () => sockets[0].ptySize(145, 42));
    expect([terminal.cols, terminal.rows]).toEqual([145, 42]);
    expect(followSizeRef.current).toEqual({ cols: 145, rows: 42 });
    // Rows already on screen were drawn for the old size: attach again from a snapshot.
    expect(sockets).toHaveLength(2);
    expect(new URL(sockets[1].url).searchParams.get("since")).toBeNull();
    expect(new URL(sockets[1].url).searchParams.get("bootstrap")).toBe("snapshot_v1");
    // It never sizes the PTY itself.
    expect(resizeFrames(sockets[0])).toHaveLength(0);

    // The size it already shows changes nothing.
    await act(async () => sockets[1].attach(false));
    await act(async () => sockets[1].ptySize(145, 42));
    expect(sockets).toHaveLength(2);
    expect(terminal.resize).toHaveBeenCalledTimes(1);

    // Once it writes, it fits its own window again and ignores reported sizes.
    await act(async () => sockets[1].writable(true));
    expect(followSizeRef.current).toBeNull();
    await act(async () => sockets[1].ptySize(90, 30));
    expect([terminal.cols, terminal.rows]).toEqual([145, 42]);
    expect(sockets).toHaveLength(2);

    // A former writer keeps its size until the new writer's size arrives.
    await act(async () => sockets[1].writable(false));
    expect(followSizeRef.current).toEqual({ cols: 145, rows: 42 });
  } finally {
    unmount();
  }
});

it("keeps fitting its own window when the PTY owner does not report size changes", async () => {
  const fit = vi.fn();
  const { sockets, terminal, followSizeRef, unmount } = await mountSizeProbe(fit);
  // Left over from an attachment whose owner did report sizes.
  followSizeRef.current = { cols: 145, rows: 42 };
  try {
    fit.mockClear();
    // A retained owner from an older version: the handshake lacks the capability.
    // This raw replay has no snapshot to refit after, so the handshake fits at once.
    await act(async () => sockets[0].attach(false, false));
    expect(followSizeRef.current).toBeNull();
    expect(fit).toHaveBeenCalledOnce();
    await act(async () => sockets[0].ptySize(145, 42));
    expect(terminal.resize).not.toHaveBeenCalled();
    expect(followSizeRef.current).toBeNull();
    expect(sockets).toHaveLength(1);

    // Losing control does not freeze the window at its current size either.
    await act(async () => sockets[0].writable(true));
    await act(async () => sockets[0].writable(false));
    expect(followSizeRef.current).toBeNull();
  } finally {
    unmount();
  }
});

it("retries at once when the network returns or the page is shown again, never after a refused close", async () => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  vi.useFakeTimers();
  const sockets: ResumeSocket[] = [];
  class ResumeSocket {
    static OPEN = 1;
    static CONNECTING = 0;
    readyState = 0;
    onopen?: () => void;
    onclose?: (event: { code: number }) => void;
    onmessage?: (event: { data: string }) => void;
    constructor(public url: string) {
      sockets.push(this);
    }
    send() {}
    close() {
      this.readyState = 3;
    }
  }
  vi.stubGlobal("WebSocket", ResumeSocket);
  const terminalRef = {
    current: {
      cols: 80,
      rows: 24,
      reset: vi.fn(),
      write: vi.fn((_data: unknown, done?: () => void) => done?.()),
      onData: () => ({ dispose() {} }),
      onResize: () => ({ dispose() {} }),
    } as unknown as Terminal,
  };
  let controls: ReturnType<typeof useAgentTerminalConnection>;
  function Probe() {
    const [reconnectTrigger, setReconnectTrigger] = useState(0);
    controls = useAgentTerminalConnection({
      activated: true,
      isRunning: true,
      isHeadless: false,
      groupId: "g1",
      actorId: "a",
      actorRuntime: "codex",
      canControl: true,
      termEpoch: 0,
      reconnectTrigger,
      setReconnectTrigger,
      terminalRef,
      inspectActorTail: false,
      takeoverOnAttach: false,
      setTerminalSignal: vi.fn(),
      clearTerminalSignal: vi.fn(),
    });
    return null;
  }
  const open = (socket: ResumeSocket) =>
    act(async () => {
      socket.readyState = 1;
      socket.onopen?.();
      socket.onmessage?.({
        data: JSON.stringify({
          type: "terminal.attach",
          ok: true,
          result: { terminal_writable: true, replay_cursor: 42, replay_end_cursor: 42 },
        }),
      });
    });
  const drop = (socket: ResumeSocket, code = 1006) =>
    act(async () => {
      socket.readyState = 3;
      socket.onclose?.({ code });
    });
  // Retrying from the delivered offset keeps the screen; a fresh attach would redraw it.
  const since = (socket: ResumeSocket) => new URL(socket.url).searchParams.get("since");
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  try {
    await act(async () => root.render(<Probe />));
    expect(since(sockets[0])).toBeNull();
    await open(sockets[0]);
    expect(controls!.connectionStatus).toBe("connected");

    // A drop waits a second for its first retry; the network coming back does not wait.
    await drop(sockets[0]);
    expect(controls!.connectionStatus).toBe("reconnecting");
    await act(async () => void window.dispatchEvent(new Event("online")));
    expect(sockets).toHaveLength(2);
    expect(since(sockets[1])).toBe("42");
    await open(sockets[1]);

    // Out of retries, the terminal stays down until the page is shown again.
    await drop(sockets[1]);
    for (let attempt = 0; attempt < 10; attempt++) {
      await act(async () => vi.advanceTimersByTimeAsync(30000));
      await drop(sockets[sockets.length - 1]);
    }
    expect(controls!.connectionStatus).toBe("disconnected");
    const exhausted = sockets.length;
    await act(async () => vi.advanceTimersByTimeAsync(120000));
    expect(sockets).toHaveLength(exhausted);
    await act(async () => void document.dispatchEvent(new Event("visibilitychange")));
    expect(sockets).toHaveLength(exhausted + 1);
    expect(since(sockets[exhausted])).toBe("42");
    await open(sockets[exhausted]);

    // A socket that is still open is left alone, and a refused close is not retried.
    await act(async () => void window.dispatchEvent(new Event("online")));
    expect(sockets).toHaveLength(exhausted + 1);
    await drop(sockets[exhausted], 4401);
    expect(controls!.connectionStatus).toBe("disconnected");
    await act(async () => void window.dispatchEvent(new Event("online")));
    await act(async () => void document.dispatchEvent(new Event("visibilitychange")));
    expect(sockets).toHaveLength(exhausted + 1);
    // A refusal can also arrive as a protocol error before a normal close.
    await act(async () => controls!.requestReconnect());
    const refused = sockets.at(-1)!;
    vi.mocked(terminalRef.current.write).mockClear();
    expect(refused).not.toBe(sockets[exhausted]);
    await act(async () => {
      refused.readyState = 1;
      refused.onopen?.();
      refused.onmessage?.({
        data: JSON.stringify({ ok: false, error: { code: "read_only_terminal" } }),
      });
    });
    await drop(refused, 1000);
    expect(controls!.attachErrorCode).toBe("read_only_terminal");
    await act(async () => vi.advanceTimersByTimeAsync(30000));
    expect(sockets.at(-1)).toBe(refused);
    expect(controls!.connectionStatus).toBe("disconnected");
    expect(terminalRef.current.write).not.toHaveBeenCalled();
    await act(async () => controls!.requestReconnect());
    expect(controls!.attachErrorCode).toBe("");
    await open(sockets.at(-1)!);
    expect(controls!.connectionStatus).toBe("connected");
    expect(controls!.attachErrorCode).toBe("");
  } finally {
    await act(async () => root.unmount());
    host.remove();
    vi.unstubAllGlobals();
    vi.useRealTimers();
  }
});

// A refused attach and a member that never finishes starting both spend the same budget.
it.each(["daemon_unavailable", "actor_not_running"])(
  "spends its retry budget when the socket opens but the attach keeps failing with %s",
  async (code) => {
    Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
    vi.useFakeTimers();
    const sockets: FailingSocket[] = [];
    class FailingSocket {
      static OPEN = 1;
      static CONNECTING = 0;
      readyState = 0;
      onopen?: () => void;
      onclose?: (event: { code: number }) => void;
      onmessage?: (event: { data: string }) => void;
      constructor(public url: string) {
        sockets.push(this);
      }
      send() {}
      close() {
        this.readyState = 3;
      }
    }
    vi.stubGlobal("WebSocket", FailingSocket);
    const terminalRef = {
      current: {
        cols: 80,
        rows: 24,
        reset: vi.fn(),
        write: (_data: unknown, done?: () => void) => done?.(),
        onData: () => ({ dispose() {} }),
        onResize: () => ({ dispose() {} }),
      } as unknown as Terminal,
    };
    let controls: ReturnType<typeof useAgentTerminalConnection>;
    const shown: string[] = [];
    function Probe({ activated = true, isRunning = true }) {
      const [reconnectTrigger, setReconnectTrigger] = useState(0);
      controls = useAgentTerminalConnection({
        activated,
        isRunning,
        isHeadless: false,
        groupId: "g1",
        actorId: "a",
        actorRuntime: "codex",
        canControl: true,
        termEpoch: 0,
        reconnectTrigger,
        setReconnectTrigger,
        terminalRef,
        inspectActorTail: false,
        takeoverOnAttach: false,
        setTerminalSignal: vi.fn(),
        clearTerminalSignal: vi.fn(),
      });
      shown.push(controls.connectionStatus);
      return null;
    }
    // The Web server accepts the socket, then the daemon refuses the attach and the socket closes.
    const refuse = (socket: FailingSocket) =>
      act(async () => {
        socket.readyState = 1;
        socket.onopen?.();
        socket.onmessage?.({
          data: JSON.stringify({
            ok: false,
            error: { code, message: "Terminal service is unavailable." },
          }),
        });
        socket.readyState = 3;
        socket.onclose?.({ code: 1000 });
      });
    const host = document.createElement("div");
    document.body.append(host);
    const root = createRoot(host);
    try {
      // Nothing is lost yet in a terminal not opened before, or whose agent stopped and came back.
      for (const step of [{ activated: false }, {}, { isRunning: false }, {}])
        await act(async () => root.render(<Probe {...step} />));
      expect(shown).not.toContain("disconnected");
      await refuse(sockets[sockets.length - 1]);
      for (let attempt = 0; attempt < 10; attempt++) {
        await act(async () => vi.advanceTimersByTimeAsync(30000));
        await refuse(sockets[sockets.length - 1]);
      }
      expect(controls!.connectionStatus).toBe("disconnected");
      const exhausted = sockets.length;
      await act(async () => vi.advanceTimersByTimeAsync(120000));
      expect(sockets).toHaveLength(exhausted);
    } finally {
      await act(async () => root.unmount());
      host.remove();
      vi.unstubAllGlobals();
      vi.useRealTimers();
    }
  },
);

it("asks an open connection whether it is alive, and replaces one that does not answer", async () => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  vi.useFakeTimers();
  const sockets: QuietSocket[] = [];
  class QuietSocket {
    static OPEN = 1;
    static CONNECTING = 0;
    readyState = 0;
    asked = 0;
    onopen?: () => void;
    onclose?: ((event: { code: number }) => void) | null;
    onmessage?: ((event: { data: string | ArrayBuffer }) => void) | null;
    constructor(public url: string) {
      sockets.push(this);
    }
    send(data: Uint8Array) {
      if (data.length === 1 && data[0] === TERMINAL_FRAME_WRITABLE) this.asked += 1;
    }
    close() {
      this.readyState = 2;
    }
  }
  vi.stubGlobal("WebSocket", QuietSocket);
  let hidden = false;
  vi.spyOn(document, "visibilityState", "get").mockImplementation(() =>
    hidden ? "hidden" : "visible",
  );
  const show = (visible: boolean) =>
    act(async () => {
      hidden = !visible;
      document.dispatchEvent(new Event("visibilitychange"));
    });
  const wait = (ms: number) => act(async () => vi.advanceTimersByTimeAsync(ms));
  const terminalRef = {
    current: {
      cols: 80,
      rows: 24,
      reset: vi.fn(),
      write: (_data: unknown, done?: () => void) => done?.(),
      onData: () => ({ dispose() {} }),
      onResize: () => ({ dispose() {} }),
    } as unknown as Terminal,
  };
  let controls: ReturnType<typeof useAgentTerminalConnection>;
  function Probe() {
    const [reconnectTrigger, setReconnectTrigger] = useState(0);
    controls = useAgentTerminalConnection({
      activated: true,
      isRunning: true,
      isHeadless: false,
      groupId: "g1",
      actorId: "a",
      actorRuntime: "codex",
      canControl: true,
      termEpoch: 0,
      reconnectTrigger,
      setReconnectTrigger,
      terminalRef,
      inspectActorTail: false,
      takeoverOnAttach: false,
      setTerminalSignal: vi.fn(),
      clearTerminalSignal: vi.fn(),
    });
    return null;
  }
  const open = (socket: QuietSocket, extra: object) =>
    act(async () => {
      socket.readyState = 1;
      socket.onopen?.();
      socket.onmessage?.({
        data: JSON.stringify({
          type: "terminal.attach",
          ok: true,
          result: { terminal_writable: true, replay_cursor: 42, replay_end_cursor: 42, ...extra },
        }),
      });
    });
  const answer = (socket: QuietSocket) => {
    const state = new TextEncoder().encode('{"terminal_writable":true}');
    return act(async () =>
      socket.onmessage?.({ data: new Uint8Array([TERMINAL_FRAME_WRITABLE, ...state]).buffer }),
    );
  };
  const query = (socket: QuietSocket) => new URL(socket.url).searchParams;
  const answers = { terminal_state_query: true };
  const root = createRoot(document.createElement("div"));
  try {
    await act(async () => root.render(<Probe />));
    await open(sockets[0], answers);

    // Nobody looks: nothing is asked. Back in front, an answer keeps the connection.
    await show(false);
    await wait(60000);
    expect(sockets[0].asked).toBe(0);
    await show(true);
    expect(sockets[0].asked).toBe(1);
    await answer(sockets[0]);
    await wait(5000);
    expect(sockets).toHaveLength(1);

    // Hidden again before the answer could arrive proves nothing.
    await show(false);
    await show(true);
    await show(false);
    await wait(5000);
    expect(sockets).toHaveLength(1);

    // No answer: a new connection continues the same screen, and takes the keyboard from nobody.
    await show(true);
    await wait(5000);
    expect(sockets).toHaveLength(2);
    expect(query(sockets[1]).get("since")).toBe("42");
    expect(query(sockets[1]).get("takeover")).toBeNull();
    await open(sockets[1], answers);
    // The dead one closing late must not disturb it.
    await act(async () => sockets[0].onclose?.({ code: 1006 }));
    await wait(1000);
    expect(controls!.connectionStatus).toBe("connected");
    expect(sockets).toHaveLength(2);

    // A page that was in front all along finds out too, as after a laptop slept.
    await wait(20000);
    expect(sockets).toHaveLength(3);

    // A server that does not answer such questions is not asked, and not taken for dead.
    await open(sockets[2], {});
    await show(false);
    await show(true);
    await wait(60000);
    expect(sockets[2].asked).toBe(0);
    expect(sockets).toHaveLength(3);
  } finally {
    await act(async () => root.unmount());
    vi.useRealTimers();
    vi.unstubAllGlobals();
    vi.restoreAllMocks();
  }
});
