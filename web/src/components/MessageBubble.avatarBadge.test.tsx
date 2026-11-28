// @vitest-environment happy-dom
import { act } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";
import { MessageBubble } from "./MessageBubble";
import type { Actor, LedgerEvent } from "../types";
import { setUiStylePrefs } from "../utils/uiStyle";

vi.mock("react-i18next", () => ({ useTranslation: () => ({ t: (key: string) => key }) }));

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

let host: HTMLDivElement;
let root: Root;

beforeEach(() => {
  setUiStylePrefs({ style: "lcd" });
  host = document.createElement("div");
  document.body.appendChild(host);
  root = createRoot(host);
});

afterEach(() => {
  act(() => root.unmount());
  setUiStylePrefs({ style: "lcd" });
  host.remove();
});

async function renderBubble(shown: LedgerEvent, actor?: Actor) {
  const actorById = new Map<string, Actor>();
  const actors: Actor[] = [];
  if (actor) {
    actorById.set(actor.id, actor);
    actors.push(actor);
  }
  await act(async () =>
    root.render(
      <MessageBubble
        event={shown}
        actorById={actorById}
        actors={actors}
        displayNameMap={new Map()}
        agentState={null}
        taskById={new Map()}
        isDark={false}
        groupId="g1"
        groupLabelById={{}}
        onReply={() => undefined}
        onShowRecipients={() => undefined}
        onCopyLink={() => undefined}
      />,
    ),
  );
}

it("retains a recorded sender_avatar_badge snapshot even if the live actor later uploads an image", async () => {
  const actor: Actor = {
    id: "fe",
    runtime: "claude",
    title: "Iron",
    avatar_asset_path:
      "state/blobs/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
    avatar_url:
      "/api/v1/groups/g1/blobs/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
    has_custom_avatar: true,
  };
  const ev: LedgerEvent = {
    id: "e1",
    group_id: "g1",
    kind: "chat.message",
    by: "fe",
    ts: "2026-11-28T15:00:00Z",
    data: {
      text: "Hello",
      to: ["user"],
      message_mode: "send",
      sender_runtime: "claude",
      sender_avatar_badge: { text: "Fe", color: "amber" },
    },
  };
  await renderBubble(ev, actor);
  const badge = host.querySelector("[data-avatar-badge]");
  expect(badge?.textContent).toBe("Fe");
  expect(badge?.getAttribute("data-avatar-badge-color")).toBe("amber");
  expect(host.querySelector(".lcd-row-who img")).toBeNull();
});

it("retains a recorded sender_avatar_path snapshot even if the live actor later switches to a badge", async () => {
  const actor: Actor = {
    id: "fe",
    runtime: "claude",
    title: "Iron",
    avatar_badge: { text: "Fe", color: "cobalt" },
    has_custom_avatar: true,
  };
  const blobPath = "state/blobs/bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
  const ev: LedgerEvent = {
    id: "e2",
    group_id: "g1",
    kind: "chat.message",
    by: "fe",
    ts: "2026-11-28T15:01:00Z",
    data: {
      text: "With image",
      to: ["user"],
      message_mode: "send",
      sender_runtime: "claude",
      sender_avatar_path: blobPath,
    },
  };
  await renderBubble(ev, actor);
  expect(host.querySelector(".lcd-row-who img")?.getAttribute("src")).toContain(
    "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
  );
  expect(host.querySelector("[data-avatar-badge]")).toBeNull();
});

it("falls back to the live actor badge when an earlier message recorded no custom avatar snapshot", async () => {
  const actor: Actor = {
    id: "fe",
    runtime: "claude",
    title: "Iron",
    avatar_badge: { text: "Fe", color: "olive" },
    has_custom_avatar: true,
  };
  const ev: LedgerEvent = {
    id: "e3",
    group_id: "g1",
    kind: "chat.message",
    by: "fe",
    ts: "2026-11-28T15:02:00Z",
    data: {
      text: "Older default-icon message",
      to: ["user"],
      message_mode: "send",
      sender_runtime: "claude",
    },
  };
  await renderBubble(ev, actor);
  const badge = host.querySelector("[data-avatar-badge]");
  expect(badge?.textContent).toBe("Fe");
  expect(badge?.getAttribute("data-avatar-badge-color")).toBe("olive");
});
