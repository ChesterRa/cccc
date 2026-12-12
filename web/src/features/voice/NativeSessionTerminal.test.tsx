// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";

vi.mock("react-i18next", () => ({ useTranslation: () => ({ t: (key: string) => key }) }));
vi.mock("@xterm/xterm/css/xterm.css", () => ({}));
vi.mock("@xterm/xterm", () => ({
  Terminal: class {
    options: Record<string, unknown> = {};
    element = document.createElement("div");
    loadAddon() {}
    open() {}
    attachCustomKeyEventHandler() {}
    focus() {}
    dispose() {}
  },
}));
vi.mock("@xterm/addon-fit", () => ({
  FitAddon: class {
    fit() {}
  },
}));
vi.mock("../../components/agentTerminal/terminalTouchScroll", () => ({
  attachTerminalTouchScroll: () => () => undefined,
}));
const connection = vi.hoisted(() => ({
  state: {} as Record<string, unknown>,
  requestReconnect: () => undefined as void,
}));
vi.mock("../../components/agentTerminal/useAgentTerminalConnection", () => ({
  useAgentTerminalConnection: () => ({
    connectionFailed: false,
    terminalWritable: true,
    canSendInput: () => true,
    requestTakeover: () => undefined,
    sendInterrupt: () => undefined,
    requestReconnect: connection.requestReconnect,
    ...connection.state,
  }),
}));

import { NativeSessionTerminal } from "./NativeSessionTerminal";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

let host: HTMLDivElement;
let root: Root;

beforeEach(() => {
  host = document.createElement("div");
  document.body.appendChild(host);
  root = createRoot(host);
});

afterEach(async () => {
  await act(async () => root.unmount());
  host.remove();
});

async function renderWith(state: Record<string, unknown>) {
  connection.state = state;
  await act(async () =>
    root.render(
      <NativeSessionTerminal
        generation="gen-1"
        scopeId="group-terminal:g1"
        isVisible
        buildWebSocketUrl={() => "ws://127.0.0.1/unused"}
        lifecycleHint=""
        rejectedHint="rejected"
        reconnectHint="reconnect-hint"
      />,
    ),
  );
}
const notice = () => host.querySelector<HTMLElement>("[data-terminal-connection-notice]");

it("says the shown screen is reconnecting, then offers Reconnect once retries stop", async () => {
  const reconnect = vi.fn();
  connection.requestReconnect = reconnect;
  await renderWith({ connectionStatus: "connected", terminalReady: true });
  expect(notice()).toBeNull();

  await renderWith({ connectionStatus: "reconnecting", terminalReady: true });
  expect(notice()!.textContent).toBe("chat:workView.connecting");
  expect(notice()!.querySelector("button")).toBeNull();

  await renderWith({ connectionStatus: "disconnected", terminalReady: true });
  expect(notice()!.textContent).toBe("connectionLostreconnect");
  await act(async () => notice()!.querySelector("button")!.click());
  expect(reconnect).toHaveBeenCalledTimes(1);
});

it("leaves a terminal that never showed a screen to the full disconnected view", async () => {
  await renderWith({ connectionStatus: "disconnected", terminalReady: false });
  expect(notice()).toBeNull();
  expect(host.textContent).toContain("codexVoiceTerminalDisconnected");
});

it("loans its interrupt key only while an attached terminal is visible and writable", async () => {
  const sendInterrupt = vi.fn();
  const publish = vi.fn();
  const render = async (visible: boolean, readOnly: boolean, writable: boolean, ready = true) => {
    connection.state = {
      connectionStatus: "connected",
      terminalReady: ready,
      terminalWritable: writable,
      sendInterrupt,
    };
    await act(async () =>
      root.render(
        <NativeSessionTerminal
          generation="gen-1"
          scopeId="codex-voice"
          isVisible={visible}
          readOnly={readOnly}
          onInterruptChange={publish}
          buildWebSocketUrl={() => "ws://127.0.0.1/unused"}
          lifecycleHint=""
          rejectedHint="rejected"
          reconnectHint="reconnect-hint"
        />,
      ),
    );
  };
  await render(false, false, true);
  await render(true, true, true);
  await render(true, false, false);
  await render(true, false, true, false);
  expect(publish).not.toHaveBeenCalled();
  await render(true, false, true);
  expect(host.textContent).not.toContain("Ctrl+C");
  expect(publish).toHaveBeenLastCalledWith({ generation: "gen-1", sendInterrupt });
  await render(false, false, true);
  expect(publish).toHaveBeenLastCalledWith(null);
  await render(true, false, true);
  await render(true, false, false);
  expect(publish).toHaveBeenLastCalledWith(null);
  await render(true, false, true);
  await act(async () => root.render(null));
  expect(publish).toHaveBeenLastCalledWith(null);
  expect(sendInterrupt).not.toHaveBeenCalled();
});
