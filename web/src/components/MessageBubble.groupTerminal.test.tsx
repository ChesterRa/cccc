// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";
import { MessageBubble } from "./MessageBubble";
import type { Actor, LedgerEvent } from "../types";
import { useGroupStore, useUIStore } from "../stores";
import { GROUP_TERMINAL_TAB } from "../features/groupTerminal/groupTerminalAccess";
import { useGroupTerminalStore } from "../features/groupTerminal/groupTerminalStore";

vi.mock("react-i18next", () => ({ useTranslation: () => ({ t: (key: string) => key }) }));

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

const TEXT = "Run this:\n\n```bash\necho hi\n```\n\nNot this:\n\n```bash\necho a\necho b\n```";

const message = (by: string, extra: Record<string, unknown> = {}): LedgerEvent => ({
  id: `e-${by}`,
  kind: "chat.message",
  by,
  ts: "2026-12-08T12:00:00Z",
  data: { text: TEXT, to: [by === "user" ? "claude" : "user"], message_mode: "send", ...extra },
});
const members = new Map([["claude", { id: "claude" } as Actor]]);

let host: HTMLDivElement;
let root: Root;

beforeEach(() => {
  useUIStore.setState({
    isWebAdmin: true,
    webReadOnly: false,
    terminalReveal: null,
    terminalRevealNonce: 0,
    chatSessions: {},
    pendingInboxOpen: false,
  });
  useGroupStore.setState({ selectedGroupId: "g1" });
  useGroupTerminalStore.setState({ byGroup: {} });
  host = document.createElement("div");
  document.body.appendChild(host);
  root = createRoot(host);
});

afterEach(() => {
  act(() => root.unmount());
  host.remove();
});

async function render(event: LedgerEvent, groupId = "g1", readOnly = false) {
  await act(async () =>
    root.render(
      <MessageBubble
        event={event}
        readOnly={readOnly}
        actorById={members}
        actors={[]}
        displayNameMap={new Map()}
        agentState={null}
        taskById={new Map()}
        isDark={false}
        groupId={groupId}
        groupLabelById={{}}
      />,
    ),
  );
  // The Markdown renderer loads lazily.
  for (let attempt = 0; attempt < 50 && !host.querySelector(".markdown-body"); attempt += 1) {
    await act(async () => new Promise((resolve) => setTimeout(resolve, 10)));
  }
  expect(host.querySelector(".markdown-body")).not.toBeNull();
}

const offered = () => host.querySelector("[data-cccc-markdown-terminal]") !== null;

it("brings a single-line command from an agent's reply to the Group terminal", async () => {
  await render(message("claude"));
  expect(offered()).toBe(true);
  const buttons = host.querySelectorAll<HTMLButtonElement>("[data-cccc-markdown-terminal]");
  expect(buttons).toHaveLength(1);

  await act(async () => buttons[0].click());
  expect(useGroupTerminalStore.getState().byGroup.g1?.prepared).toBe("echo hi");
  expect(useUIStore.getState().terminalReveal).toMatchObject({
    groupId: "g1",
    actorId: GROUP_TERMINAL_TAB,
  });
  expect(useUIStore.getState().chatSessions.g1.workView).toBe("terminals");
});

it("offers nothing on the user's own message, in another Group, read-only or without admin", async () => {
  await render(message("user"));
  expect(offered()).toBe(false);

  await render(message("claude"), "g2");
  expect(offered()).toBe(false);

  await render(message("claude"), "g1", true);
  expect(offered()).toBe(false);

  useUIStore.setState({ isWebAdmin: false });
  await render(message("claude"));
  expect(offered()).toBe(false);
  expect(useGroupTerminalStore.getState().byGroup).toEqual({});
});

it("offers nothing on a copy from another Group, another instance or a non-member", async () => {
  await render(message("claude", { src_group_id: "g-other" }));
  expect(offered()).toBe(false);

  await render(message("connect:instance-b"));
  expect(offered()).toBe(false);

  await render(message("former-member"));
  expect(offered()).toBe(false);
});

it("offers it on Chet's messages in the Group too", async () => {
  await render(message("svc:chet"));
  expect(offered()).toBe(true);
});

it("offers nothing while the pending inbox stands in for the work area", async () => {
  useUIStore.setState({ pendingInboxOpen: true });
  await render(message("claude"));
  expect(offered()).toBe(false);
});
