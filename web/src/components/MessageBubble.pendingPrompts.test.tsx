// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, expect, it, vi } from "vite-plus/test";
import { MessageBubble } from "./MessageBubble";
import {
  createPendingReplyStore,
  PendingReplyStoreContext,
} from "../features/pendingReplies/store";
import {
  LivePendingStatusContext,
  type LivePendingStatus,
} from "../features/pendingReplies/liveStatusContext";
import { useUIStore } from "../stores/useUIStore";
import type { LedgerEvent } from "../types";

vi.mock("react-i18next", () => ({ useTranslation: () => ({ t: (key: string) => key }) }));

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });

// The store is read on the client, as in the app; a server render would see its initial state.
async function render(event: LedgerEvent, replyStore = true, live?: LivePendingStatus) {
  const host = document.createElement("div");
  const root = createRoot(host);
  await act(async () =>
    root.render(
      <PendingReplyStoreContext.Provider value={replyStore ? createPendingReplyStore() : null}>
        <LivePendingStatusContext.Provider value={live ? { [String(event.id)]: live } : null}>
          <MessageBubble
            event={event}
            actorById={new Map()}
            actors={[]}
            displayNameMap={new Map()}
            agentState={null}
            taskById={new Map()}
            isDark={false}
            groupId="g_local"
            groupLabelById={{}}
            onReply={() => undefined}
            onShowRecipients={() => undefined}
            onOpenSource={() => undefined}
          />
        </LivePendingStatusContext.Provider>
      </PendingReplyStoreContext.Provider>,
    ),
  );
  const markup = host.innerHTML;
  await act(async () => root.unmount());
  return markup;
}

const toUser: LedgerEvent = {
  id: "to-user",
  kind: "chat.message",
  by: "worker",
  data: { message_mode: "request_reply", to: ["user"], text: "Which path?" },
  _obligation_status: {
    user: { reply_requested: true, replied: false, cancelled: false, delivery_state: "" },
  },
  _user_request: { question: "none", requester: "available" },
};

const betweenMembers: LedgerEvent = {
  id: "to-worker",
  kind: "chat.message",
  by: "lead",
  data: { message_mode: "request_reply", to: ["worker"], text: "Report back." },
};

afterEach(() => {
  useUIStore.setState({ showPendingPrompts: true });
  localStorage.removeItem("cccc-pending-prompts");
});

it("marks a request to the user only while the 'Waiting for you' indicators are shown", async () => {
  // The reply card marks the request, in place of the header's tag.
  const shown = await render(toUser);
  expect(shown).toContain("data-pending-reply");

  useUIStore.getState().setShowPendingPrompts(false);
  const off = await render(toUser);
  expect(off).toContain("Which path?");
  expect(off).not.toContain("needReply");
  expect(off).not.toContain("data-pending-reply");
});

it("leaves a request to the user unmarked while the reply store is still loading", async () => {
  useUIStore.getState().setShowPendingPrompts(false);
  expect(await render(toUser, false)).not.toContain("needReply");
  useUIStore.getState().setShowPendingPrompts(true);
  // Without a reply card, the header names the request instead.
  expect(await render(toUser, false)).toContain("needReply");
});

it("keeps the mark on a request between members while the indicators are off", async () => {
  useUIStore.getState().setShowPendingPrompts(false);
  const markup = await render(betweenMembers);
  expect(markup).toContain("needReply");
});

it("words a question for the page until its status is read, and keeps its text if it cannot be", async () => {
  const text = "Which path?\n\nA. Left\nB. Right\n\nRecommended: A — Shorter\n\nReply with A or B.";
  const asked: LedgerEvent = {
    id: "asked",
    kind: "chat.message",
    by: "worker",
    data: {
      message_mode: "request_reply",
      to: ["user"],
      text,
      question: {
        v: 1,
        prompt: "Which path?",
        options: [
          { id: "A", label: "Left" },
          { id: "B", label: "Right" },
        ],
        recommended: { option_id: "A", reason: "Shorter" },
      },
    },
  };
  const unread = await render(asked, true, { status: null, checking: true, settled: false });
  expect(unread).toContain("Left");
  expect(unread).toContain("pendingReply.recommended: A — Shorter");
  expect(unread).not.toContain("Reply with A or B.");
  const failed = await render(asked, true, { status: null, checking: true, settled: true });
  expect(failed).toContain("Reply with A or B.");
});
