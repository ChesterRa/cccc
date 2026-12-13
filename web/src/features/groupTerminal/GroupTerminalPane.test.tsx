// @vitest-environment happy-dom
import { act, type ReactNode } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, describe, expect, it, vi } from "vite-plus/test";
import type { NativeTerminalControls } from "../voice/NativeSessionTerminal";

vi.mock("react-i18next", () => ({
  useTranslation: () => ({
    t: (key: string, values?: { name?: string }) =>
      key === "groupTerminal.chet" ? "Chet" : values?.name ? `${key} ${values.name}` : key,
  }),
}));
const api = vi.hoisted(() => {
  type Status = {
    group_id: string;
    running: boolean;
    generation: string;
    chet_available?: boolean;
  };
  const answer = () =>
    Promise.resolve({
      ok: true,
      result: { group_id: "g1", running: true, generation: "gen-1" } as Status,
    });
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
const copy = vi.hoisted(() => ({ copyTextToClipboard: vi.fn(() => Promise.resolve(true)) }));
vi.mock("../../utils/copy", () => copy);

// What the terminal would send: everything goes through the pane's input transform, as
// xterm's onData does for typing, terminal.input and terminal.paste alike.
const sent: string[] = [];
let transform: { current: ((data: string) => string) | null } = { current: null };
let reportCollaboration: (value: Record<string, unknown>) => void = () => undefined;
// Whether the mocked terminal reports a live, writable connection, and its focus calls.
let footerConnected = true;
let footerWritable = true;
const terminalFocus = vi.fn();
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
    const rows = ["$ ls", "notes.txt"];
    const terminal = {
      paste: emit,
      input: emit,
      focus: terminalFocus,
      modes: { applicationCursorKeysMode: false },
      buffer: {
        active: {
          length: rows.length,
          getLine: (y: number) =>
            rows[y] === undefined
              ? undefined
              : { isWrapped: false, translateToString: () => rows[y] },
        },
      },
    };
    return renderFooter({
      terminalRef: { current: terminal } as unknown as NativeTerminalControls["terminalRef"],
      writable: footerWritable,
      connected: footerConnected,
    });
  },
}));

import { GroupTerminalPane } from "./GroupTerminalPane";
import {
  parseGroupTerminalCollaboration,
  type GroupTerminalMember,
} from "./groupTerminalCollaborationModel";
import { EMPTY_GROUP_TERMINAL, useGroupTerminalStore } from "./groupTerminalStore";

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

let host: HTMLDivElement;
let root: Root;

beforeEach(async () => {
  vi.clearAllMocks();
  sent.length = 0;
  footerConnected = true;
  footerWritable = true;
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
    root.render(<GroupTerminalPane groupId="g1" titleId="title" isVisible density="full" />),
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

it("offers the one-per-page layout in the full grid pane", async () => {
  const onMaximize = vi.fn();
  await act(async () =>
    root.render(
      <GroupTerminalPane
        groupId="g1"
        titleId="title"
        isVisible
        density="full"
        onMaximize={onMaximize}
      />,
    ),
  );
  expect(host.textContent).toContain("groupTerminal.where");
  await act(async () => button("workView.maximize").click());
  expect(onMaximize).toHaveBeenCalledOnce();
});

it("restores the previous layout from a compact title bar", async () => {
  const onRestoreLayout = vi.fn();
  await act(async () =>
    root.render(
      <GroupTerminalPane
        groupId="g1"
        titleId="title"
        isVisible
        density="compact"
        onRestoreLayout={onRestoreLayout}
        restoreLayout={2}
      />,
    ),
  );
  await act(async () => button("workView.restore").click());
  expect(onRestoreLayout).toHaveBeenCalledOnce();
});

it("pages the grid from a sideways swipe on its title bar while shown, like an agent pane", async () => {
  const onPage = vi.fn();
  const swipe = (dx: number) => {
    const title = host.querySelector("#title")!;
    for (const [type, x] of [
      ["pointerdown", 200],
      ["pointerup", 200 + dx],
    ] as const) {
      title.dispatchEvent(
        new PointerEvent(type, {
          bubbles: true,
          pointerId: 1,
          pointerType: "touch",
          isPrimary: true,
          clientX: x,
          clientY: 20,
        }),
      );
    }
  };
  const render = (isVisible: boolean) =>
    act(async () =>
      root.render(
        <GroupTerminalPane
          groupId="g1"
          titleId="title"
          isVisible={isVisible}
          density="compact"
          onPage={onPage}
        />,
      ),
    );
  await render(true);
  await act(async () => swipe(-120));
  await act(async () => swipe(120));
  expect(onPage.mock.calls).toEqual([[1], [-1]]);
  await render(false);
  await act(async () => swipe(-120));
  expect(onPage).toHaveBeenCalledTimes(2);
});

it("dismisses an unopened pane without opening or stopping a shell", async () => {
  const onDismissPane = vi.fn();
  await act(async () => {
    useGroupTerminalStore.setState({ byGroup: { g1: { ...EMPTY_GROUP_TERMINAL, loaded: true } } });
    root.render(
      <GroupTerminalPane
        groupId="g1"
        titleId="title"
        isVisible
        density="compact"
        onDismissPane={onDismissPane}
      />,
    );
  });
  await act(async () => button("groupTerminal.hidePane").click());
  expect(onDismissPane).toHaveBeenCalledOnce();
  expect(api.startGroupTerminal).not.toHaveBeenCalled();
  expect(api.stopGroupTerminal).not.toHaveBeenCalled();
});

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

describe("the paste key", () => {
  const original = Object.getOwnPropertyDescriptor(navigator, "clipboard");
  const setClipboard = (value: unknown) =>
    Object.defineProperty(navigator, "clipboard", { value, configurable: true });
  afterEach(() => {
    if (original) Object.defineProperty(navigator, "clipboard", original);
    else delete (navigator as { clipboard?: unknown }).clipboard;
  });
  const pasteKey = () =>
    host.querySelector<HTMLButtonElement>('[aria-label="groupTerminal.pasteClipboard"]')!;
  const box = () => host.querySelector<HTMLElement>("[data-group-terminal-paste-box]");
  const fill = (text: string) =>
    act(async () => {
      const field = box()!.querySelector("textarea")!;
      Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")!.set!.call(
        field,
        text,
      );
      field.dispatchEvent(new Event("input", { bubbles: true }));
    });
  const submit = () =>
    host.querySelector<HTMLButtonElement>("[data-group-terminal-paste-box-submit]")!;

  it("pastes the clipboard straight in when the page can read it", async () => {
    setClipboard({ readText: () => Promise.resolve("pwd") });
    await act(async () => pasteKey().click());
    expect(sent).toEqual(["pwd"]);
    expect(box()).toBeNull();
  });

  it("asks for the text in a box when the page has no clipboard access", async () => {
    setClipboard(undefined);
    await act(async () => pasteKey().click());
    expect(box()).not.toBeNull();
    expect(submit().disabled).toBe(true);
    await act(async () => ctrl().click());
    await fill("ls -la");
    await act(async () => submit().click());
    // As written, though Ctrl was held: a held Ctrl is for typing.
    expect(sent).toEqual(["ls -la"]);
    expect(ctrl().getAttribute("aria-pressed")).toBe("false");
    expect(box()).toBeNull();
  });

  it("falls back to the box when reading the clipboard is refused, and can be dismissed", async () => {
    setClipboard({ readText: () => Promise.reject(new Error("denied")) });
    await act(async () => pasteKey().click());
    expect(box()).not.toBeNull();
    await fill("echo hi");
    const discard = [...box()!.querySelectorAll("button")].find(
      (item) => item.textContent === "groupTerminal.discard",
    )!;
    await act(async () => discard.click());
    expect(box()).toBeNull();
    expect(sent).toEqual([]);
    // The brought command beside it stays.
    expect(useGroupTerminalStore.getState().byGroup.g1?.prepared).toBe("d");
  });
});

it("lays the recent output out as text to select on a phone, and copies all of it", async () => {
  const toggle = () => host.querySelector<HTMLButtonElement>("[data-group-terminal-select-text]")!;
  const view = () => host.querySelector<HTMLElement>("[data-group-terminal-select-view]");
  await act(async () => toggle().click());
  expect(view()!.querySelector("pre")!.textContent).toBe("$ ls\nnotes.txt");
  expect(toggle().getAttribute("aria-pressed")).toBe("true");
  const copyAll = host.querySelector<HTMLButtonElement>("[data-group-terminal-copy-all]")!;
  await act(async () => copyAll.click());
  expect(copy.copyTextToClipboard).toHaveBeenCalledWith("$ ls\nnotes.txt");
  expect(copyAll.textContent).toBe("common:copied");
  await act(async () => button("common:done")!.click());
  expect(view()).toBeNull();
  // The header button opens and closes it too, and Escape closes only this view.
  await act(async () => toggle().click());
  await act(async () => toggle().click());
  expect(view()).toBeNull();
  await act(async () => toggle().click());
  const escape = new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true });
  await act(async () => void document.dispatchEvent(escape));
  expect(view()).toBeNull();
  expect(escape.defaultPrevented).toBe(true);
  expect(sent).toEqual([]);
});

const members = [
  { id: "peer", title: "Reviewer", running: true },
  { id: "idle", title: "Stopped writer", running: false },
  { id: "web", title: "Web helper", running: true, runtime: "grok_web_model" },
];
const button = (label: string) =>
  [...document.querySelectorAll<HTMLButtonElement>("button")].find(
    (item) => item.textContent === label || item.getAttribute("aria-label") === label,
  )!;

/** Shows the terminal with this collaboration state, as the daemon reports it. */
async function collaborate(
  state: Record<string, unknown>,
  roster: GroupTerminalMember[] = members,
) {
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
      <GroupTerminalPane groupId="g1" titleId="title" isVisible density="full" members={roster} />,
    ),
  );
}

it("distinguishes invitees before a switch and keeps the selected ID for the request", async () => {
  const roster = [
    { id: "a", title: "Editor", running: true },
    { id: "b", title: "Editor", running: true },
    { id: "c", title: "Chet", running: true },
    { id: "d", title: "Editor", running: false },
  ];
  await collaborate({ invited: null }, roster);
  await act(async () => button("groupTerminal.invite").click());
  expect(button("Chet")).toBeTruthy();
  expect(button("Editor · d").getAttribute("aria-disabled")).toBe("true");
  await act(async () => button("Chet · c").click());
  expect(api.inviteToGroupTerminal).toHaveBeenCalledWith("g1", "gen-1", {
    kind: "member",
    actor_id: "c",
  });

  await collaborate({ invited: { kind: "member", actor_id: "a" } }, roster.slice(0, 2));
  const details = host.querySelector<HTMLButtonElement>("[data-group-terminal-invitee] button")!;
  expect(details.textContent).toContain("Editor · a");
  await act(async () => details.click());
  expect(document.querySelector("[data-group-terminal-recent]")?.textContent).toContain(
    "Editor · a",
  );
  expect(document.querySelector("[data-group-terminal-switch]")?.textContent).not.toContain(
    "Editor · a",
  );
  await act(async () => button("Editor · b").click());
  expect(api.inviteToGroupTerminal).toHaveBeenLastCalledWith("g1", "gen-1", {
    kind: "member",
    actor_id: "b",
  });
});

it("keeps the hidden invitee's name and lock without adding it to the switch list", async () => {
  const lock = {
    request_id: "req-1",
    reason: "review",
    minutes: 1,
    expires_at_ms: Date.now() + 60000,
    held: true,
  };
  await collaborate({ invited: { kind: "member", actor_id: "chet" }, lock }, []);
  expect(host.querySelector("[data-group-terminal-lock-held]")?.textContent).toContain("ID chet");
  await typed("x");
  expect(sent).toEqual([""]);
  await act(async () =>
    host.querySelector<HTMLButtonElement>("[data-group-terminal-invitee] button")!.click(),
  );
  expect(document.querySelector("[data-group-terminal-switch]")?.textContent).not.toContain(
    "ID chet",
  );
  expect(button("Chet")).toBeTruthy();
});

it("invites a member or Chet from the title bar", async () => {
  await collaborate({ invited: null });
  api.fetchGroupTerminalStatus.mockClear();
  await act(async () => button("groupTerminal.invite").click());
  // Opening the menu reads the status again, for Chet's current state.
  expect(api.fetchGroupTerminalStatus).toHaveBeenCalledWith("g1");
  expect(button("Chet").getAttribute("aria-disabled")).toBeNull();
  // A stopped member is shown dimmed with the reason and does nothing; the terminal
  // never takes a Web Model agent, so that one is not listed at all.
  const stopped = button("Stopped writer");
  expect(stopped.getAttribute("aria-disabled")).toBe("true");
  expect(stopped.title).toBe("groupTerminal.memberUnavailable");
  expect(button("Web helper")).toBeUndefined();
  expect(document.body.textContent).toContain("groupTerminal.inviteStoppedHint");
  await act(async () => stopped.click());
  expect(api.inviteToGroupTerminal).not.toHaveBeenCalled();
  await act(async () => button("Reviewer").click());
  expect(api.inviteToGroupTerminal).toHaveBeenCalledWith("g1", "gen-1", {
    kind: "member",
    actor_id: "peer",
  });
});

it("dims Chet when the status read says it cannot be invited", async () => {
  await collaborate({ invited: null });
  api.fetchGroupTerminalStatus.mockResolvedValueOnce({
    ok: true,
    result: { group_id: "g1", running: true, generation: "gen-1", chet_available: false },
  });
  await act(async () => button("groupTerminal.invite").click());
  const chet = button("Chet");
  expect(chet.getAttribute("aria-disabled")).toBe("true");
  expect(chet.title).toBe("groupTerminal.collabChetUnavailable");
  await act(async () => chet.click());
  expect(api.inviteToGroupTerminal).not.toHaveBeenCalled();
  // The usable choices come first.
  const labels = [...document.querySelectorAll("[data-group-terminal-invite-menu] button")].map(
    (item) => item.textContent,
  );
  expect(labels).toEqual(["Reviewer", "Stopped writer", "Chet"]);
});

it("offers Chet again when a later read fails or does not say", async () => {
  await collaborate({ invited: null });
  const chetDisabled = async () => {
    await act(async () => button("groupTerminal.invite").click());
    const state = button("Chet").getAttribute("aria-disabled");
    await act(async () => button("groupTerminal.invite").click());
    return state;
  };
  api.fetchGroupTerminalStatus.mockResolvedValueOnce({
    ok: true,
    result: { group_id: "g1", running: true, generation: "gen-1", chet_available: false },
  });
  expect(await chetDisabled()).toBe("true");
  // A failed read leaves Chet unknown, so the daemon decides on invite.
  api.fetchGroupTerminalStatus.mockResolvedValueOnce({
    ok: false,
    error: { code: "network", message: "offline" },
  } as never);
  expect(await chetDisabled()).toBeNull();
  api.fetchGroupTerminalStatus.mockResolvedValueOnce({
    ok: true,
    result: { group_id: "g1", running: true, generation: "gen-1", chet_available: false },
  });
  expect(await chetDisabled()).toBe("true");
  // So does a read that does not report it.
  expect(await chetDisabled()).toBeNull();
});

it("points an invited member with no input yet to reloading its tools, not Chet", async () => {
  await collaborate({ invited: { kind: "member", actor_id: "peer" }, recent_writes: [] });
  const details = () =>
    host.querySelector<HTMLButtonElement>("[data-group-terminal-invitee] button")!;
  await act(async () => details().click());
  const hint = document.querySelector("[data-group-terminal-reload-hint]")!;
  expect(hint.textContent).toContain("groupTerminal.reloadToolsHint");
  expect(hint.querySelector("a")?.getAttribute("href")).toContain(
    "guide/local-sessions#upgrade-an-existing-integration",
  );
  await act(async () => details().click());
  await collaborate({ invited: { kind: "chet" }, recent_writes: [] });
  await act(async () => details().click());
  expect(document.querySelector("[data-group-terminal-reload-hint]")).toBeNull();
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
  expect(switchTo.textContent).toContain("Chet");
  // The current invitee is not offered; a stopped member is shown dimmed, with the same hint.
  expect(switchTo.textContent).not.toContain("Reviewer");
  expect(button("Stopped writer").getAttribute("aria-disabled")).toBe("true");
  expect(switchTo.textContent).toContain("groupTerminal.inviteStoppedHint");
  expect(switchTo.textContent).not.toContain("Web helper");
  await act(async () => button("Chet").click());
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
  expect(host.querySelector("[data-group-terminal-invitee]")?.textContent).toContain("Chet");
  await act(async () => reportCollaboration({ rev: 1, invited: null }));
  expect(host.querySelector("[data-group-terminal-invitee]")).toBeTruthy();
});

describe("opening the shell from the pane", () => {
  const pane = (keyboardFocus: boolean, isVisible = true) => (
    <GroupTerminalPane
      groupId="g1"
      titleId="title"
      isVisible={isVisible}
      density="full"
      keyboardFocus={keyboardFocus}
    />
  );
  const openButton = () => host.querySelector<HTMLButtonElement>("[data-group-terminal-open]")!;
  const showClosed = async (keyboardFocus: boolean) => {
    footerConnected = false;
    api.fetchGroupTerminalStatus.mockResolvedValue({
      ok: true,
      result: { group_id: "g1", running: false, generation: "" },
    });
    useGroupTerminalStore.setState({ byGroup: { g1: { ...EMPTY_GROUP_TERMINAL, loaded: true } } });
    await act(async () => root.render(pane(keyboardFocus)));
  };
  const connect = async (keyboardFocus: boolean) => {
    footerConnected = true;
    await act(async () => root.render(pane(keyboardFocus)));
  };

  it("moves the keyboard into the shell it opened, once, when that connects", async () => {
    api.startGroupTerminal.mockResolvedValue({
      ok: true,
      result: { group_id: "g1", running: true, generation: "gen-2" },
    });
    await showClosed(true);
    await act(async () => openButton().click());
    expect(host.querySelector("[data-group-terminal-open]")).toBeNull();
    expect(terminalFocus).not.toHaveBeenCalled();
    await connect(true);
    expect(terminalFocus).toHaveBeenCalledTimes(1);
    await connect(true);
    expect(terminalFocus).toHaveBeenCalledTimes(1);
  });

  it("leaves a focus the user has moved elsewhere meanwhile", async () => {
    api.startGroupTerminal.mockResolvedValue({
      ok: true,
      result: { group_id: "g1", running: true, generation: "gen-2" },
    });
    await showClosed(true);
    await act(async () => openButton().click());
    const elsewhere = document.createElement("input");
    document.body.appendChild(elsewhere);
    elsewhere.focus();
    await connect(true);
    expect(terminalFocus).not.toHaveBeenCalled();
    elsewhere.remove();
  });

  it("keeps a phone's soft keyboard down until the user taps the terminal", async () => {
    api.startGroupTerminal.mockResolvedValue({
      ok: true,
      result: { group_id: "g1", running: true, generation: "gen-2" },
    });
    await showClosed(false);
    await act(async () => openButton().click());
    await connect(false);
    expect(terminalFocus).not.toHaveBeenCalled();
  });

  it("drops the request when the user leaves the pane while it connects", async () => {
    api.startGroupTerminal.mockResolvedValue({
      ok: true,
      result: { group_id: "g1", running: true, generation: "gen-2" },
    });
    await showClosed(true);
    await act(async () => openButton().click());
    api.fetchGroupTerminalStatus.mockResolvedValue({
      ok: true,
      result: { group_id: "g1", running: true, generation: "gen-2" },
    });
    await act(async () => root.render(pane(true, false)));
    footerConnected = true;
    await act(async () => root.render(pane(true, true)));
    expect(useGroupTerminalStore.getState().byGroup.g1.running).toBe(true);
    expect(terminalFocus).not.toHaveBeenCalled();
  });

  it("does not move the keyboard into a read-only attachment", async () => {
    api.startGroupTerminal.mockResolvedValue({
      ok: true,
      result: { group_id: "g1", running: true, generation: "gen-2" },
    });
    await showClosed(true);
    await act(async () => openButton().click());
    footerWritable = false;
    await connect(true);
    expect(terminalFocus).not.toHaveBeenCalled();
  });

  it("drops the request when the open fails, so a later connection keeps its focus", async () => {
    api.startGroupTerminal.mockResolvedValue({
      ok: false,
      error: { code: "group_workspace_unavailable", message: "no workspace" },
    });
    await showClosed(true);
    await act(async () => openButton().click());
    expect(useGroupTerminalStore.getState().byGroup.g1.failure).not.toBeNull();
    useGroupTerminalStore.setState({
      byGroup: {
        g1: { ...EMPTY_GROUP_TERMINAL, loaded: true, running: true, generation: "gen-3" },
      },
    });
    await connect(true);
    expect(terminalFocus).not.toHaveBeenCalled();
  });
});
