// @vitest-environment happy-dom
import { act, type ReactNode } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";
import type { NativeTerminalControls } from "../voice/NativeSessionTerminal";

vi.mock("react-i18next", () => ({ useTranslation: () => ({ t: (key: string) => key }) }));
const api = vi.hoisted(() => {
  const answer = () =>
    Promise.resolve({ ok: true, result: { group_id: "g1", running: true, generation: "gen-1" } });
  return {
    fetchGroupTerminalStatus: vi.fn(answer),
    startGroupTerminal: vi.fn(),
    stopGroupTerminal: vi.fn(),
    getGroupTerminalWebSocketUrl: () => "ws://127.0.0.1/unused",
    inviteToGroupTerminal: vi.fn(answer),
    endGroupTerminalCollab: vi.fn(answer),
    pauseGroupTerminalAgent: vi.fn(answer),
    decideGroupTerminalLock: vi.fn(answer),
    unlockGroupTerminal: vi.fn(answer),
    clearGroupTerminalPaste: vi.fn(answer),
  };
});
vi.mock("../../services/api/groupTerminal", () => api);

// What the terminal would send: everything goes through the pane's input transform, as
// xterm's onData does for typing, terminal.input and terminal.paste alike.
const sent: string[] = [];
let transform: { current: ((data: string) => string) | null } = { current: null };
let reportCollaboration: (value: Record<string, unknown>) => void = () => undefined;
vi.mock("../voice/NativeSessionTerminal", () => ({
  NativeSessionTerminal: ({
    transformInputRef,
    onCollaboration,
    renderFooter,
  }: {
    transformInputRef: typeof transform;
    onCollaboration: typeof reportCollaboration;
    renderFooter: (controls: NativeTerminalControls) => ReactNode;
  }) => {
    transform = transformInputRef;
    reportCollaboration = onCollaboration;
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
import { parseGroupTerminalCollaboration } from "./groupTerminalCollaboration";
import { EMPTY_GROUP_TERMINAL, useGroupTerminalStore } from "./groupTerminalStore";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

let host: HTMLDivElement;
let root: Root;

beforeEach(async () => {
  vi.clearAllMocks();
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

it("keeps Ctrl held through focus and mouse reports and replies", async () => {
  await act(async () => ctrl().click());
  // Tapping the terminal on a phone focuses it and, with mouse tracking on, reports the tap.
  await typed("\x1b[I");
  await typed("\x1b[<0;12;3M\x1b[<0;12;3m");
  await typed("\x1b[24;80R");
  expect(ctrl().getAttribute("aria-pressed")).toBe("true");
  await typed("c");
  await typed("\x1b[O");
  expect(sent).toEqual(["\x1b[I", "\x1b[<0;12;3M\x1b[<0;12;3m", "\x1b[24;80R", "\x03", "\x1b[O"]);
  expect(ctrl().getAttribute("aria-pressed")).toBe("false");
});

it("releases Ctrl on a key that has no control form", async () => {
  await act(async () => ctrl().click());
  await typed("\x1b[A");
  await typed("c");
  expect(sent).toEqual(["\x1b[A", "c"]);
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

const members = [
  { id: "peer", title: "Reviewer", running: true },
  { id: "idle", title: "Stopped writer", running: false },
];
const button = (label: string) =>
  [...document.querySelectorAll<HTMLButtonElement>("button")].find(
    (item) => item.textContent === label || item.getAttribute("aria-label") === label,
  )!;

/** Shows the terminal with this collaboration state, as the daemon reports it. */
async function collaborate(state: Record<string, unknown>) {
  useGroupTerminalStore.setState({
    byGroup: {
      g1: {
        ...EMPTY_GROUP_TERMINAL,
        loaded: true,
        running: true,
        generation: "gen-1",
        collaboration: parseGroupTerminalCollaboration({ rev: 1, ...state }),
      },
    },
  });
  await act(async () =>
    root.render(
      <GroupTerminalPane
        groupId="g1"
        titleId="title"
        isVisible
        compact={false}
        onExpand={() => undefined}
        members={members}
      />,
    ),
  );
}

it("invites a member or Chet from the title bar", async () => {
  await collaborate({ invited: null });
  await act(async () => button("groupTerminal.invite").click());
  expect(button("groupTerminal.chet")).toBeTruthy();
  // A stopped member would be refused, so it is not offered.
  expect(button("Stopped writer")).toBeUndefined();
  expect(document.body.textContent).toContain("groupTerminal.inviteStoppedHint");
  await act(async () => button("Reviewer").click());
  expect(api.inviteToGroupTerminal).toHaveBeenCalledWith("g1", "gen-1", {
    kind: "member",
    actor_id: "peer",
  });
});

it("shows who is invited, pauses its input and ends the collaboration", async () => {
  await collaborate({ invited: { kind: "member", actor_id: "peer" } });
  expect(host.querySelector("[data-group-terminal-invitee]")?.textContent).toContain("Reviewer");
  const pause = host.querySelector<HTMLButtonElement>("[data-group-terminal-pause]")!;
  expect(pause.getAttribute("aria-pressed")).toBe("false");
  await act(async () => pause.click());
  expect(api.pauseGroupTerminalAgent).toHaveBeenCalledWith("g1", "gen-1", true);
  await act(async () =>
    host.querySelector<HTMLButtonElement>("[data-group-terminal-end-collab]")!.click(),
  );
  expect(api.endGroupTerminalCollab).toHaveBeenCalledWith("g1", "gen-1");
});

it("does not mark a newly switched invitee as having just sent input", async () => {
  await collaborate({ invited: { kind: "chet" }, recent_writes: [] });
  // The previous invitee sent something a moment ago.
  useGroupTerminalStore.setState((state) => ({
    byGroup: { g1: { ...state.byGroup.g1!, inputSeenAt: Date.now() } },
  }));
  await act(async () => undefined);
  const mark = host.querySelector("[data-group-terminal-invitee] span[aria-hidden]")!;
  expect(mark.className).not.toContain("color-accent-primary");
});

it("invites someone else directly from the invitee's details", async () => {
  await collaborate({ invited: { kind: "member", actor_id: "peer" } });
  await act(async () =>
    host.querySelector<HTMLButtonElement>("[data-group-terminal-invitee] button")!.click(),
  );
  const switchTo = document.querySelector("[data-group-terminal-switch]")!;
  expect(switchTo.textContent).toContain("groupTerminal.chet");
  // The current invitee and stopped members are not offered.
  expect(switchTo.textContent).not.toContain("Reviewer");
  expect(switchTo.textContent).not.toContain("Stopped writer");
  await act(async () => button("groupTerminal.chet").click());
  expect(api.inviteToGroupTerminal).toHaveBeenCalledWith("g1", "gen-1", { kind: "chet" });
});

it("asks before the agent's lock, then drops keys while it holds it", async () => {
  const lock = { request_id: "req-1", reason: "migrate", minutes: 5, expires_at_ms: null };
  await collaborate({ invited: { kind: "chet" }, lock: { ...lock, held: false } });
  expect(host.querySelector("[data-group-terminal-lock-request]")).toBeTruthy();
  await act(async () => button("groupTerminal.lockApprove").click());
  expect(api.decideGroupTerminalLock).toHaveBeenCalledWith("g1", "gen-1", "req-1", true);

  await collaborate({
    invited: { kind: "chet" },
    lock: { ...lock, held: true, expires_at_ms: Date.now() + 300_000 },
  });
  await typed("x");
  await typed("\x1b[I");
  expect(sent).toEqual(["", "\x1b[I"]);
  expect(button("Esc").disabled).toBe(true);
  await act(async () =>
    host.querySelector<HTMLButtonElement>("[data-group-terminal-unlock]")!.click(),
  );
  expect(api.unlockGroupTerminal).toHaveBeenCalledWith("g1", "gen-1");
});

it("lets the user confirm an unfinished paste is handled", async () => {
  await collaborate({ invited: null, interrupted_paste_id: "17" });
  await act(async () => button("groupTerminal.pasteHandled").click());
  expect(api.clearGroupTerminalPaste).toHaveBeenCalledWith("g1", "gen-1", "17");
});

it("follows the collaboration state the connection reports", async () => {
  await collaborate({ invited: null });
  await act(async () => reportCollaboration({ rev: 2, invited: { kind: "chet" } }));
  expect(host.querySelector("[data-group-terminal-invitee]")?.textContent).toContain(
    "groupTerminal.chet",
  );
  await act(async () => reportCollaboration({ rev: 1, invited: null }));
  expect(host.querySelector("[data-group-terminal-invitee]")).toBeTruthy();
});
