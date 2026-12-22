// @vitest-environment happy-dom
import { act, createRef } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vite-plus/test";
import type { GroupDoc, LedgerEvent } from "../types";

vi.mock("react-i18next", async (original) => ({
  ...(await original<typeof import("react-i18next")>()),
  useTranslation: () => ({ t: (key: string) => key, i18n: { language: "en" } }),
}));
vi.mock("./modals/ActorConfigModal", () => ({ ActorConfigModal: () => null }));
vi.mock("./layout/MobileMenuSheet", () => ({ MobileMenuSheet: () => null }));
vi.mock("./modals/CreateGroupModal", () => ({ CreateGroupModal: () => null }));
vi.mock("./modals/GroupEditModal", () => ({ GroupEditModal: () => null }));
vi.mock("./modals/InboxModal", () => ({ InboxModal: () => null }));
vi.mock("./modals/RecipientsModal", () => ({ RecipientsModal: () => null }));
vi.mock("./presentation/PresentationPinModal", () => ({ PresentationPinModal: () => null }));

import { AppModals } from "./AppModals";
import { useGroupStore, useModalStore, useUIStore } from "../stores";

const file = { kind: "file", path: "state/blobs/a", title: "export.csv", bytes: 3 };
let host: HTMLDivElement;
let root: ReturnType<typeof createRoot>;
let sent: Array<{ path: string; body: Record<string, unknown> }>;

beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  sent = [];
  vi.spyOn(globalThis, "fetch").mockImplementation(async (input, init) => {
    const path = new URL(String(input), "http://localhost").pathname;
    if (path.endsWith("/send")) sent.push({ path, body: JSON.parse(String(init?.body)) });
    const result = path.endsWith("/actors") ? { actors: [{ id: "dev" }, { id: "reviewer" }] } : {};
    return new Response(JSON.stringify({ ok: true, result }), {
      headers: { "content-type": "application/json" },
    });
  });
  useUIStore.setState({ activeTab: "chat", chatSessions: {}, busy: "", isSmallScreen: false });
  useGroupStore.setState({
    selectedGroupId: "g_a",
    groupDoc: { group_id: "g_a", state: "active" } as GroupDoc,
    groups: [{ group_id: "g_a", state: "active" }],
    actors: [{ id: "dev" }, { id: "reviewer" }],
    chatByGroup: {},
  });
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
});

afterEach(async () => {
  await act(async () => root.unmount());
  host.remove();
  useModalStore.getState().setRelayModal(null);
  useUIStore.getState().dismissError();
  vi.restoreAllMocks();
});

async function openForward(data: LedgerEvent["data"]) {
  const event: LedgerEvent = { id: "evt-original", kind: "chat.message", by: "dev", data };
  useModalStore.getState().setRelayModal("evt-original", "g_a", event);
  await act(async () =>
    root.render(
      <AppModals
        codexVoice={{} as React.ComponentProps<typeof AppModals>["codexVoice"]}
        isDark={false}
        theme="light"
        textScale={100}
        ccccHome="/fixture-only"
        composerRef={createRef()}
        onStartReply={vi.fn()}
        onNativeActorCreated={vi.fn()}
        onThemeChange={vi.fn()}
        onTextScaleChange={vi.fn()}
        onDeleteGroup={vi.fn()}
        fetchContext={vi.fn()}
        onOpenMember={vi.fn()}
        canManageGroups
      />,
    ),
  );
  await act(async () => new Promise((resolve) => setTimeout(resolve, 20)));
}

function dialog() {
  return host.querySelector<HTMLElement>('[aria-labelledby="relay-modal-title"]');
}

async function click(label: string) {
  const found = [...dialog()!.querySelectorAll("button")].find((el) => el.textContent === label);
  if (!found) throw new Error(`Missing button ${label}`);
  await act(async () => found.click());
}

it("forwards a message and a ticked file to another member of the same group", async () => {
  await openForward({ text: "Done", quote_text: "Is it done?", attachments: [file] });
  await click("reviewer");
  await act(async () =>
    dialog()!.querySelector<HTMLInputElement>('input[type="checkbox"]')!.click(),
  );
  await click("relay.relay");
  expect(sent).toEqual([
    {
      path: "/api/v1/groups/g_a/send",
      body: {
        text: "Original message (from dev):\nDone",
        by: "user",
        to: ["reviewer"],
        quote_text: "Is it done?",
        path: "",
        message_mode: "send",
        src_group_id: "g_a",
        src_event_id: "evt-original",
        attachments: [file],
      },
    },
  ]);
  expect(dialog()).toBeNull();
});

it("forwards a file on its own", async () => {
  await openForward({ text: "", attachments: [file] });
  await click("reviewer");
  await act(async () =>
    dialog()!.querySelector<HTMLInputElement>('input[type="checkbox"]')!.click(),
  );
  await click("relay.relay");
  expect(sent).toHaveLength(1);
  expect(sent[0].body).toMatchObject({ text: "", to: ["reviewer"], attachments: [file] });
});
