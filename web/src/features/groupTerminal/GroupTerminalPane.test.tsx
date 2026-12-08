// @vitest-environment happy-dom
import { act, type ReactNode } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";
import type { NativeTerminalControls } from "../voice/NativeSessionTerminal";

vi.mock("react-i18next", () => ({ useTranslation: () => ({ t: (key: string) => key }) }));
vi.mock("../../services/api/groupTerminal", () => ({
  fetchGroupTerminalStatus: () =>
    Promise.resolve({ ok: true, result: { group_id: "g1", running: true, generation: "gen-1" } }),
  startGroupTerminal: vi.fn(),
  stopGroupTerminal: vi.fn(),
  getGroupTerminalWebSocketUrl: () => "ws://127.0.0.1/unused",
}));

// What the terminal would send: everything goes through the pane's input transform, as
// xterm's onData does for typing, terminal.input and terminal.paste alike.
const sent: string[] = [];
let transform: { current: ((data: string) => string) | null } = { current: null };
vi.mock("../voice/NativeSessionTerminal", () => ({
  NativeSessionTerminal: ({
    transformInputRef,
    renderFooter,
  }: {
    transformInputRef: typeof transform;
    renderFooter: (controls: NativeTerminalControls) => ReactNode;
  }) => {
    transform = transformInputRef;
    const emit = (data: string) => sent.push(transform.current ? transform.current(data) : data);
    const terminal = { paste: emit, input: emit, modes: { applicationCursorKeysMode: false } };
    return renderFooter({
      terminalRef: { current: terminal } as unknown as NativeTerminalControls["terminalRef"],
      writable: true,
      connected: true,
    });
  },
}));

import { GroupTerminalPane } from "./GroupTerminalPane";
import { EMPTY_GROUP_TERMINAL, useGroupTerminalStore } from "./groupTerminalStore";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

let host: HTMLDivElement;
let root: Root;

beforeEach(async () => {
  sent.length = 0;
  useGroupTerminalStore.setState({
    byGroup: {
      g1: {
        ...EMPTY_GROUP_TERMINAL,
        loaded: true,
        running: true,
        generation: "gen-1",
        prepared: "d",
      },
    },
  });
  host = document.createElement("div");
  document.body.appendChild(host);
  root = createRoot(host);
  await act(async () =>
    root.render(
      <GroupTerminalPane
        groupId="g1"
        titleId="title"
        isVisible
        compact={false}
        onExpand={() => undefined}
      />,
    ),
  );
});

afterEach(async () => {
  await act(async () => root.unmount());
  host.remove();
});

const ctrl = () =>
  [...host.querySelectorAll<HTMLButtonElement>("button")].find(
    (button) => button.textContent === "Ctrl",
  )!;
const typed = (data: string) => act(async () => void sent.push(transform.current?.(data) ?? data));

it("turns only the next typed character into a control key", async () => {
  await act(async () => ctrl().click());
  expect(ctrl().getAttribute("aria-pressed")).toBe("true");
  await typed("c");
  await typed("c");
  expect(sent).toEqual(["\x03", "c"]);
  expect(ctrl().getAttribute("aria-pressed")).toBe("false");
});

it("pastes a brought command as written while Ctrl is held, and releases Ctrl", async () => {
  await act(async () => ctrl().click());
  await act(async () =>
    host.querySelector<HTMLButtonElement>("[data-group-terminal-paste]")!.click(),
  );
  expect(sent).toEqual(["d"]);
  expect(ctrl().getAttribute("aria-pressed")).toBe("false");
  expect(useGroupTerminalStore.getState().byGroup.g1?.prepared).toBeNull();
});

it("lets a system paste through unchanged while Ctrl is held", async () => {
  await act(async () => ctrl().click());
  await act(async () => {
    host
      .querySelector("[data-group-terminal-pane]")!
      .dispatchEvent(new Event("paste", { bubbles: true }));
  });
  await typed("d");
  expect(sent).toEqual(["d"]);
  expect(ctrl().getAttribute("aria-pressed")).toBe("false");
});
