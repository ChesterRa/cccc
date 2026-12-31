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
function mount(replyStore = true) {
  const host = document.createElement("div");
  const root = createRoot(host);
  const store = replyStore ? createPendingReplyStore() : null;
  const show = (event: LedgerEvent, live?: LivePendingStatus) =>
    act(async () =>
      root.render(
        <PendingReplyStoreContext.Provider value={store}>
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
  return { host, show, unmount: () => act(async () => root.unmount()) };
}

async function render(event: LedgerEvent, replyStore = true, live?: LivePendingStatus) {
  const { host, show, unmount } = mount(replyStore);
  await show(event, live);
  const markup = host.innerHTML;
  await unmount();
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

function askedWith(context: string): LedgerEvent {
  return {
    ...toUser,
    data: {
      ...toUser.data,
      text: "Recorded message",
      question: {
        v: 1,
        context,
        prompt: "Which path?",
        options: [
          { id: "A", label: "Left" },
          { id: "B", label: "Right" },
        ],
      },
    },
    _user_request: { question: "valid", requester: "available" },
  };
}

it("puts the pending question first and keeps its context open ahead of the answer form", async () => {
  const question = askedWith("Check the route.\n\nWhich path?");
  const markup = await render(question);
  expect(markup.match(/Which path\?/g)).toHaveLength(1);
  expect(markup.indexOf("Which path?")).toBeLessThan(markup.indexOf("Check the route."));
  const body = document.createElement("div");
  body.innerHTML = markup;
  const details = body.querySelector("details");
  expect(details?.open).toBe(true);
  expect(details?.textContent).toContain("Check the route.");
  expect(details?.querySelector("form")).toBeNull();
  expect(body.querySelector("form[data-pending-reply]")?.textContent).toContain("Left");
});

it("omits the disclosure when the prompt is all the sender wrote", async () => {
  for (const context of ["", "  Which path? "]) {
    const markup = await render(askedWith(context));
    expect(markup.match(/Which path\?/g)).toHaveLength(1);
    expect(markup).not.toContain("<details");
  }
});

it("keeps a folded explanation folded when a question closes, without folding the next one", async () => {
  const question = askedWith("Check the route.");
  for (const state of ["replied", "cancelled"]) {
    const { host, show, unmount } = mount();
    try {
      await show(question);
      const details = host.querySelector("details")!;
      details.open = false;
      await show({
        ...question,
        _obligation_status: { user: { ...toUser._obligation_status!.user!, [state]: true } },
      });
      expect(host.querySelector("details")).toBe(details);
      expect(details.open).toBe(false);
      expect(host.querySelector("form")).toBeNull();
      expect(host.textContent).toContain("A. Left");
      expect(details.textContent).not.toContain("A. Left");
      await show({ ...question, id: "another" });
      expect(host.querySelector("details")?.open).toBe(true);
    } finally {
      await unmount();
    }
  }
});
