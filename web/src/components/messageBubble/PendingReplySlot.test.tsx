// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { expect, it, vi } from "vite-plus/test";
import { PendingSummaryContext } from "../../features/pendingReplies/context";
import {
  createPendingReplyStore,
  PendingReplyStoreContext,
  replyKey,
} from "../../features/pendingReplies/store";
import { useUIStore } from "../../stores/useUIStore";
import type { LedgerEvent } from "../../types";
import { PendingReplySlot } from "./PendingReplySlot";
import { requestEvent as event } from "./PendingReplySlot.fixtures";

const mocks = vi.hoisted(() => ({
  answer: vi.fn(),
  cancel: vi.fn(),
  append: vi.fn(),
  update: vi.fn(),
  groups: {} as Record<string, { events: LedgerEvent[] }>,
  selectedGroupId: "g1",
}));
vi.mock("../../services/api/pendingReplies", () => ({ answerPendingReply: mocks.answer }));
vi.mock("../../services/api/context", () => ({ cancelReplyRequest: mocks.cancel }));
vi.mock("react-i18next", () => ({
  useTranslation: () => ({
    t: (key: string, values?: { choice?: string }) =>
      values?.choice ? `${key}: ${values.choice}` : key,
  }),
}));
vi.mock("../../stores", () => ({
  useGroupStore: Object.assign(
    (select: (state: { chatByGroup: typeof mocks.groups }) => unknown) =>
      select({ chatByGroup: mocks.groups }),
    {
      getState: () => ({
        appendEvent: mocks.append,
        updateObligationStatus: mocks.update,
        selectedGroupId: mocks.selectedGroupId,
        chatByGroup: mocks.groups,
      }),
    },
  ),
}));

it.each([
  {
    version: "a plain choice",
    note: "",
    answer: { v: 1, option_id: "A" },
    text: "Selected A: Alpha",
  },
  {
    version: "a choice with a note",
    note: "only after review",
    answer: { v: 2, option_id: "A", note: "only after review" },
    text: "Selected A: Alpha\n\nNote: only after review",
  },
])(
  "retains an uncertain answer, $version, and retries the identical request before marking it answered",
  async ({ note, answer, text }) => {
    (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
    mocks.answer.mockReset();
    mocks.append.mockReset();
    mocks.update.mockReset();
    const host = document.createElement("div");
    document.body.append(host);
    const root = createRoot(host);
    const store = createPendingReplyStore();
    const refresh = vi.fn();
    mocks.answer.mockResolvedValueOnce({ ok: false, error: { code: "NETWORK_ERROR" } });
    let finishRetry!: () => void;
    mocks.answer.mockImplementationOnce(
      (_group, _source, clientId) =>
        new Promise((resolve) => {
          finishRetry = () =>
            resolve({
              ok: true,
              result: {
                event: {
                  id: "response",
                  group_id: "g1",
                  by: "user",
                  kind: "chat.message",
                  data: {
                    reply_to: "r1",
                    to: ["peer"],
                    client_id: clientId,
                    message_mode: "send",
                    answer,
                    text,
                  },
                },
              },
            });
        }),
    );
    try {
      await act(async () =>
        root.render(
          <PendingSummaryContext.Provider value={{ summaries: {}, refresh }}>
            <PendingReplyStoreContext.Provider value={store}>
              <PendingReplySlot event={event} groupId="g1" onUseComposer={() => {}} />
            </PendingReplyStoreContext.Provider>
          </PendingSummaryContext.Provider>,
        ),
      );
      const choice = host.querySelector<HTMLInputElement>('input[type="radio"]')!;
      await act(async () => choice.click());
      if (note) {
        await act(async () =>
          host.querySelector<HTMLButtonElement>("[data-ask-add-note]")!.click(),
        );
        const input = host.querySelector<HTMLTextAreaElement>("textarea")!;
        await act(async () => {
          Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")!.set!.call(
            input,
            note,
          );
          input.dispatchEvent(new Event("input", { bubbles: true }));
        });
      }
      await act(async () =>
        host
          .querySelector<HTMLFormElement>("form")!
          .dispatchEvent(new Event("submit", { bubbles: true, cancelable: true })),
      );
      const first = mocks.answer.mock.calls[0];
      expect(first[3]).toEqual(answer);
      expect(store.getState().entries[replyKey("g1", "r1")].attempt?.phase).toBe("uncertain");
      expect(choice.disabled).toBe(true);
      expect(mocks.append).not.toHaveBeenCalled();
      // A failed status refresh loses the current projection, but the retry
      // must retain the question as it was when the answer was submitted.
      await act(async () =>
        root.render(
          <PendingSummaryContext.Provider value={{ summaries: {}, refresh }}>
            <PendingReplyStoreContext.Provider value={store}>
              <PendingReplySlot
                event={{ ...event, _obligation_status: undefined, _user_request: undefined }}
                groupId="g1"
                onUseComposer={() => {}}
              />
            </PendingReplyStoreContext.Provider>
          </PendingSummaryContext.Provider>,
        ),
      );
      // While uncertain the retained note is shown, read-only, and the retry key is the card's
      // only button.
      if (note) expect(host.querySelector<HTMLTextAreaElement>("textarea")?.value).toBe(note);
      const retry = host.querySelector<HTMLButtonElement>(
        'button[type="button"]:not([data-ask-add-note])',
      )!;
      expect(retry).not.toBeNull();
      await act(async () => retry.click());
      // The same client id and the same answer, the note word for word.
      expect(mocks.answer.mock.calls[1]).toEqual(first);
      expect(host.querySelector("form")).not.toBeNull();
      expect(store.getState().entries[replyKey("g1", "r1")].attempt?.phase).toBe("sending");
      // Another status read can see closure before this client's retry returns.
      await act(async () =>
        root.render(
          <PendingSummaryContext.Provider value={{ summaries: {}, refresh }}>
            <PendingReplyStoreContext.Provider value={store}>
              <PendingReplySlot
                event={{
                  ...event,
                  _obligation_status: {
                    user: {
                      reply_requested: true,
                      replied: true,
                      cancelled: false,
                      delivery_state: "",
                    },
                  },
                }}
                groupId="g1"
                onUseComposer={() => {}}
              />
            </PendingReplyStoreContext.Provider>
          </PendingSummaryContext.Provider>,
        ),
      );
      await act(async () => finishRetry());
      expect(store.getState().entries[replyKey("g1", "r1")].closed).toBe("answered");
      expect(host.textContent).toContain("pendingReply.answeredChoice: A");
      expect(mocks.append).toHaveBeenCalledOnce();
      expect(mocks.update).toHaveBeenCalledOnce();
      expect(refresh).toHaveBeenCalledOnce();
    } finally {
      await act(async () => root.unmount());
      host.remove();
    }
  },
);

it.each([
  { place: "a Group it has read", events: [event], added: true },
  { place: "a Group it has not opened", events: undefined, added: false },
  { place: "a Group opened without a read", events: [], added: false },
])(
  "adds a confirmed answer to the conversation of $place only if that is read history",
  async ({ events, added }) => {
    (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
    mocks.answer.mockReset();
    mocks.append.mockReset();
    mocks.update.mockReset();
    mocks.answer.mockImplementationOnce((_group, _source, clientId) =>
      Promise.resolve({
        ok: true,
        result: {
          event: {
            id: "response",
            group_id: "g1",
            kind: "chat.message",
            by: "user",
            data: {
              client_id: clientId,
              reply_to: "r1",
              to: ["peer"],
              message_mode: "send",
              answer: { v: 1, option_id: "A" },
              text: "Selected A: Alpha",
            },
          },
        },
      }),
    );
    // Answered from the list of every Group's requests, while another Group is selected.
    mocks.selectedGroupId = "other";
    if (events) mocks.groups.g1 = { events };
    const host = document.createElement("div");
    document.body.append(host);
    const root = createRoot(host);
    const store = createPendingReplyStore();
    const refresh = vi.fn();
    try {
      await act(async () =>
        root.render(
          <PendingSummaryContext.Provider value={{ summaries: {}, refresh }}>
            <PendingReplyStoreContext.Provider value={store}>
              <PendingReplySlot event={event} groupId="g1" />
            </PendingReplyStoreContext.Provider>
          </PendingSummaryContext.Provider>,
        ),
      );
      await act(async () => host.querySelector<HTMLInputElement>('input[type="radio"]')!.click());
      await act(async () =>
        host
          .querySelector<HTMLFormElement>("form")!
          .dispatchEvent(new Event("submit", { bubbles: true, cancelable: true })),
      );
      expect(store.getState().entries[replyKey("g1", "r1")].closed).toBe("answered");
      expect(mocks.append).toHaveBeenCalledTimes(added ? 1 : 0);
      expect(mocks.update).toHaveBeenCalledExactlyOnceWith(
        "r1",
        { reply: expect.objectContaining({ id: "response" }) },
        "g1",
      );
      expect(refresh).toHaveBeenCalledOnce();
    } finally {
      mocks.selectedGroupId = "g1";
      mocks.groups = {};
      await act(async () => root.unmount());
      host.remove();
    }
  },
);

it("sends a choice with a note as the second answer version, and a plain choice as the first", async () => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  mocks.answer.mockReset();
  mocks.answer.mockResolvedValue({ ok: false, error: { code: "invalid_answer" } });
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  const store = createPendingReplyStore();
  try {
    await act(async () =>
      root.render(
        <PendingSummaryContext.Provider value={{ summaries: {}, refresh: vi.fn() }}>
          <PendingReplyStoreContext.Provider value={store}>
            <PendingReplySlot event={event} groupId="g1" onUseComposer={() => {}} />
          </PendingReplyStoreContext.Provider>
        </PendingSummaryContext.Provider>,
      ),
    );
    const send = () =>
      act(async () =>
        host
          .querySelector<HTMLFormElement>("form")!
          .dispatchEvent(new Event("submit", { bubbles: true, cancelable: true })),
      );
    await act(async () => host.querySelector<HTMLInputElement>('input[type="radio"]')!.click());
    await send();
    expect(mocks.answer.mock.calls[0][3]).toEqual({ v: 1, option_id: "A" });
    await act(async () => host.querySelector<HTMLButtonElement>("[data-ask-add-note]")!.click());
    const input = host.querySelector<HTMLTextAreaElement>("textarea")!;
    await act(async () => {
      Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, "value")!.set!.call(
        input,
        "only after review",
      );
      input.dispatchEvent(new Event("input", { bubbles: true }));
    });
    await send();
    expect(mocks.answer.mock.calls[1][3]).toEqual({
      v: 2,
      option_id: "A",
      note: "only after review",
    });
  } finally {
    await act(async () => root.unmount());
    host.remove();
  }
});

it("shows a request without a question as an ordinary message while the prompts are off", async () => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  mocks.answer.mockReset();
  mocks.answer.mockResolvedValueOnce({ ok: false, error: { code: "NETWORK_ERROR" } });
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  const store = createPendingReplyStore();
  const plain: LedgerEvent = {
    ...event,
    data: { to: ["user"], message_mode: "request_reply", text: "Which path?" },
    _user_request: { question: "none", requester: "available" },
  };
  const render = (request: LedgerEvent) =>
    act(async () =>
      root.render(
        <PendingReplyStoreContext.Provider value={store}>
          <PendingReplySlot event={request} groupId="g1" onUseComposer={() => {}} />
        </PendingReplyStoreContext.Provider>,
      ),
    );
  try {
    useUIStore.getState().setShowPendingPrompts(false);
    await render(plain);
    expect(host.innerHTML).toBe("");
    await render({
      ...plain,
      _obligation_status: {
        user: { reply_requested: true, replied: true, cancelled: false, delivery_state: "" },
      },
    });
    expect(host.innerHTML).toBe("");

    // A question keeps its choices, without the emphasis of the prompts.
    await render(event);
    expect(host.querySelectorAll('input[type="radio"]')).toHaveLength(3);
    expect(host.querySelector("form")?.hasAttribute("data-pending-reply-quiet")).toBe(true);

    // An answer written before the prompts were turned off can still be retried.
    useUIStore.getState().setShowPendingPrompts(true);
    await render(plain);
    expect(host.querySelector("form")?.hasAttribute("data-pending-reply-quiet")).toBe(false);
    await act(async () =>
      store.getState().setDraft(replyKey("g1", "r1"), { selection: null, text: "Left" }),
    );
    await act(async () =>
      host
        .querySelector<HTMLFormElement>("form")!
        .dispatchEvent(new Event("submit", { bubbles: true, cancelable: true })),
    );
    expect(store.getState().entries[replyKey("g1", "r1")].attempt?.phase).toBe("uncertain");
    useUIStore.getState().setShowPendingPrompts(false);
    await render(plain);
    expect(host.querySelector("button")?.textContent).toBe("pendingReply.retrySame");
  } finally {
    useUIStore.getState().setShowPendingPrompts(true);
    localStorage.removeItem("cccc-pending-prompts");
    await act(async () => root.unmount());
    host.remove();
  }
});

it("shows no card for a request whose status no read has covered yet", async () => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  const store = createPendingReplyStore();
  // As the bubble passes it before the first live read: the status is withheld.
  const unread: LedgerEvent = { ...event, _user_request: undefined, _obligation_status: undefined };
  const render = (request: LedgerEvent, settled?: boolean) =>
    act(async () =>
      root.render(
        <PendingReplyStoreContext.Provider value={store}>
          <PendingReplySlot event={request} groupId="g1" checking settled={settled} />
        </PendingReplyStoreContext.Provider>,
      ),
    );
  try {
    await render(unread, false);
    expect(host.innerHTML).toBe("");
    // A finished read without its status, or a failed one, does say so.
    await render(unread, true);
    expect(host.querySelector("[data-pending-reply-closed]")?.textContent).toBe(
      "pendingReply.unknown",
    );
    // Where no live read is made, the event's own status decides, as before.
    await render(unread);
    expect(host.querySelector("[data-pending-reply-closed]")?.textContent).toBe(
      "pendingReply.unknown",
    );
    // A known request shows its form even before the read that confirms it finishes.
    await render(event, false);
    expect(host.querySelectorAll('input[type="radio"]')).toHaveLength(3);
  } finally {
    await act(async () => root.unmount());
    host.remove();
  }
});

it("shows a loaded recorded choice, but never labels a mismatched reply as an answer", async () => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  const store = createPendingReplyStore();
  const closed = {
    ...event,
    _obligation_status: {
      user: { reply_requested: true, replied: true, cancelled: false, delivery_state: "" },
    },
    _user_request: {
      question: "valid" as const,
      requester: "available" as const,
      reply_event_id: "a1",
    },
  };
  const reply: LedgerEvent = {
    id: "a1",
    kind: "chat.message",
    by: "user",
    data: {
      reply_to: "r1",
      to: ["peer"],
      message_mode: "send",
      answer: { v: 1, option_id: "B" },
      text: "Selected B: Beta",
    },
  };
  const render = () =>
    act(async () =>
      root.render(
        <PendingReplyStoreContext.Provider value={store}>
          <PendingReplySlot event={closed} groupId="g1" onUseComposer={() => {}} />
        </PendingReplyStoreContext.Provider>,
      ),
    );
  try {
    mocks.groups.g1 = { events: [reply] };
    await render();
    expect(host.textContent).toContain("pendingReply.answeredChoice: B");
    mocks.groups.g1 = { events: [{ ...reply, data: { ...reply.data, text: "Different answer" } }] };
    await render();
    expect(host.textContent).not.toContain("pendingReply.answeredChoice: B");
  } finally {
    mocks.groups = {};
    await act(async () => root.unmount());
    host.remove();
  }
});

it("keeps an answer uncertain if the success receipt describes a different answer", async () => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  mocks.answer.mockReset();
  mocks.answer.mockImplementationOnce((_group, _source, clientId) =>
    Promise.resolve({
      ok: true,
      result: {
        event: {
          id: "a1",
          group_id: "g1",
          kind: "chat.message",
          by: "user",
          data: {
            client_id: clientId,
            reply_to: "r1",
            to: ["peer"],
            message_mode: "send",
            answer: { v: 1, option_id: "B" },
            text: "Selected B: Beta",
          },
        },
      },
    }),
  );
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  const store = createPendingReplyStore();
  try {
    await act(async () =>
      root.render(
        <PendingReplyStoreContext.Provider value={store}>
          <PendingReplySlot event={event} groupId="g1" onUseComposer={() => {}} />
        </PendingReplyStoreContext.Provider>,
      ),
    );
    await act(async () => host.querySelector<HTMLInputElement>('input[type="radio"]')!.click());
    await act(async () =>
      host
        .querySelector<HTMLFormElement>("form")!
        .dispatchEvent(new Event("submit", { bubbles: true, cancelable: true })),
    );
    expect(store.getState().entries[replyKey("g1", "r1")].attempt?.phase).toBe("uncertain");
    expect(store.getState().entries[replyKey("g1", "r1")].confirmed).toBe(false);
  } finally {
    await act(async () => root.unmount());
    host.remove();
  }
});

it("ignores a completion after the authenticated scope has been removed", async () => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  mocks.answer.mockReset();
  mocks.append.mockReset();
  mocks.update.mockReset();
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  const store = createPendingReplyStore();
  let finish!: (value: unknown) => void;
  mocks.answer.mockReturnValueOnce(
    new Promise((resolve) => {
      finish = resolve;
    }),
  );
  try {
    await act(async () =>
      root.render(
        <PendingReplyStoreContext.Provider value={store}>
          <PendingReplySlot event={event} groupId="g1" onUseComposer={() => {}} />
        </PendingReplyStoreContext.Provider>,
      ),
    );
    await act(async () => host.querySelector<HTMLInputElement>('input[type="radio"]')!.click());
    await act(async () =>
      host
        .querySelector<HTMLFormElement>("form")!
        .dispatchEvent(new Event("submit", { bubbles: true, cancelable: true })),
    );
    const clientId = mocks.answer.mock.calls[0][2];
    await act(async () => store.getState().retainGroups([]));
    await act(async () =>
      finish({
        ok: true,
        result: {
          event: {
            id: "response",
            group_id: "g1",
            kind: "chat.message",
            by: "user",
            data: {
              reply_to: "r1",
              client_id: clientId,
              to: ["peer"],
              message_mode: "send",
              answer: { v: 1, option_id: "A" },
              text: "Selected A: Alpha",
            },
          },
        },
      }),
    );
    expect(mocks.append).not.toHaveBeenCalled();
    expect(mocks.update).not.toHaveBeenCalled();
  } finally {
    await act(async () => root.unmount());
    host.remove();
  }
});

it.each([
  ["invalid_source_event", true],
  ["requester_unavailable", true],
  ["requester_unknown", true],
  ["unsupported_request_source", true],
  ["question_unavailable", true],
  // A requester on another computer takes text only, but it can be switched back before an
  // earlier upload reaches the write.
  ["attachments_unsupported", false],
  ["invalid_args", false],
  ["invalid_answer", false],
  ["permission_denied", false],
  ["idempotency_conflict", false],
  // Refused before the write, but an earlier upload may still be on its way to it.
  ["invalid_request", false],
  ["attachment_too_large", false],
  ["invalid_attachments", false],
  ["idempotency_unavailable", false],
  ["ledger_unreadable", false],
])("resolves an uncertain attempt on %s only when the lookup finished", async (code, resolves) => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  mocks.answer.mockReset();
  mocks.answer.mockResolvedValueOnce({ ok: false, error: { code: "NETWORK_ERROR" } });
  mocks.answer.mockResolvedValueOnce({ ok: false, error: { code } });
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  const store = createPendingReplyStore();
  try {
    await act(async () =>
      root.render(
        <PendingReplyStoreContext.Provider value={store}>
          <PendingReplySlot event={event} groupId="g1" onUseComposer={() => {}} />
        </PendingReplyStoreContext.Provider>,
      ),
    );
    await act(async () => host.querySelector<HTMLInputElement>('input[type="radio"]')!.click());
    await act(async () =>
      host
        .querySelector<HTMLFormElement>("form")!
        .dispatchEvent(new Event("submit", { bubbles: true, cancelable: true })),
    );
    await act(async () => host.querySelector<HTMLButtonElement>('button[type="button"]')!.click());
    const entry = store.getState().entries[replyKey("g1", "r1")];
    expect(entry.attempt?.phase ?? null).toBe(resolves ? null : "uncertain");
    expect(entry.draft.selection).toEqual({ kind: "option", id: "A" });
  } finally {
    await act(async () => root.unmount());
    host.remove();
  }
});

it.each([
  { label: "unavailable question", requester: "unavailable" as const, withQuestion: true },
  { label: "unavailable plain request", requester: "unavailable" as const, withQuestion: false },
  { label: "requesterUnknown question", requester: "unknown" as const, withQuestion: true },
])(
  "closes a stuck $label once, guards double clicks, and refreshes summary",
  async ({ requester, withQuestion }) => {
    (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
    mocks.cancel.mockReset();
    mocks.update.mockReset();
    let resolveClose!: (value: unknown) => void;
    mocks.cancel.mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          resolveClose = resolve;
        }),
    );
    const stuck: LedgerEvent = withQuestion
      ? { ...event, _user_request: { question: "valid", requester } }
      : {
          ...event,
          data: { to: ["user"], message_mode: "request_reply", text: "Need your input" },
          _user_request: { question: "none", requester },
        };
    const host = document.createElement("div");
    document.body.append(host);
    const root = createRoot(host);
    const store = createPendingReplyStore();
    const refresh = vi.fn();
    try {
      await act(async () =>
        root.render(
          <PendingSummaryContext.Provider value={{ summaries: {}, refresh }}>
            <PendingReplyStoreContext.Provider value={store}>
              <PendingReplySlot event={stuck} groupId="g1" onUseComposer={() => {}} />
            </PendingReplyStoreContext.Provider>
          </PendingSummaryContext.Provider>,
        ),
      );
      const button = () =>
        host.querySelector<HTMLButtonElement>("[data-pending-reply-close-request]");
      expect(button()).not.toBeNull();
      expect(button()!.textContent).toBe("pendingReply.closeRequest");
      await act(async () => {
        button()!.click();
        button()!.click();
      });
      expect(mocks.cancel).toHaveBeenCalledExactlyOnceWith("g1", "r1");
      expect(button()!.disabled).toBe(true);
      expect(button()!.textContent).toBe("pendingReply.closing");
      await act(async () =>
        resolveClose({
          ok: true,
          result: {
            event: {
              kind: "chat.reply_request.cancelled",
              by: "user",
              data: { source_event_id: "r1" },
            },
          },
        }),
      );
      expect(mocks.update).toHaveBeenCalledExactlyOnceWith("r1", { cancelled: true }, "g1");
      expect(refresh).toHaveBeenCalledOnce();
      expect(button()).toBeNull();
      expect(host.querySelector('[role="status"] p')?.textContent).toBe("pendingReply.withdrawn");
    } finally {
      await act(async () => root.unmount());
      host.remove();
    }
  },
);

it("shows an alert when closing a stuck request fails and allows retrying", async () => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  mocks.cancel.mockReset();
  mocks.update.mockReset();
  mocks.cancel
    .mockResolvedValueOnce({
      ok: false,
      error: { code: "PERMISSION_DENIED", message: "Only operators can cancel" },
    })
    .mockResolvedValueOnce({ ok: false, error: { code: "NETWORK_ERROR" } })
    .mockResolvedValueOnce({
      ok: true,
      result: {
        duplicate: true,
        event: {
          kind: "chat.reply_request.cancelled",
          by: "system",
          data: { source_event_id: "r1", reason: "requester_removed", actor_id: "peer" },
        },
      },
    });
  const stuck: LedgerEvent = {
    ...event,
    _user_request: { question: "valid", requester: "unavailable" },
  };
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  const store = createPendingReplyStore();
  const refresh = vi.fn();
  try {
    await act(async () =>
      root.render(
        <PendingSummaryContext.Provider value={{ summaries: {}, refresh }}>
          <PendingReplyStoreContext.Provider value={store}>
            <PendingReplySlot event={stuck} groupId="g1" onUseComposer={() => {}} />
          </PendingReplyStoreContext.Provider>
        </PendingSummaryContext.Provider>,
      ),
    );
    const button = () =>
      host.querySelector<HTMLButtonElement>("[data-pending-reply-close-request]");
    await act(async () => button()!.click());
    expect(host.querySelector('[role="alert"]')?.textContent).toBe("Only operators can cancel");
    expect(button()!.disabled).toBe(false);
    expect(mocks.update).not.toHaveBeenCalled();
    expect(refresh).not.toHaveBeenCalled();

    await act(async () => button()!.click());
    expect(host.querySelector('[role="alert"]')?.textContent).toBe("pendingReply.closeFailed");
    expect(button()!.disabled).toBe(false);

    await act(async () => button()!.click());
    expect(mocks.update).toHaveBeenCalledExactlyOnceWith(
      "r1",
      { cancelled: true, cancelReason: "requester_removed" },
      "g1",
    );
    expect(refresh).toHaveBeenCalledOnce();
    expect(host.querySelector('[role="alert"]')).toBeNull();
    expect(host.querySelector('[role="status"] p')?.textContent).toBe(
      "pendingReply.requesterRemoved",
    );
  } finally {
    await act(async () => root.unmount());
    host.remove();
  }
});

it("ignores close completion after losing scope or resetting the store", async () => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  mocks.cancel.mockReset();
  mocks.update.mockReset();
  let resolveScope!: (value: unknown) => void;
  let resolveClear!: (value: unknown) => void;
  mocks.cancel
    .mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          resolveScope = resolve;
        }),
    )
    .mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          resolveClear = resolve;
        }),
    );
  const stuck: LedgerEvent = {
    ...event,
    _user_request: { question: "valid", requester: "unavailable" },
  };
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  const store = createPendingReplyStore();
  const refresh = vi.fn();
  try {
    await act(async () =>
      root.render(
        <PendingSummaryContext.Provider value={{ summaries: {}, refresh }}>
          <PendingReplyStoreContext.Provider value={store}>
            <PendingReplySlot event={stuck} groupId="g1" onUseComposer={() => {}} />
          </PendingReplyStoreContext.Provider>
        </PendingSummaryContext.Provider>,
      ),
    );
    await act(async () =>
      host.querySelector<HTMLButtonElement>("[data-pending-reply-close-request]")!.click(),
    );
    await act(async () => store.getState().retainGroups([]));
    await act(async () => resolveScope({ ok: true, result: {} }));
    expect(mocks.update).not.toHaveBeenCalled();
    expect(refresh).not.toHaveBeenCalled();
    expect(store.getState().entries[replyKey("g1", "r1")]).toBeUndefined();

    await act(async () =>
      host.querySelector<HTMLButtonElement>("[data-pending-reply-close-request]")!.click(),
    );
    await act(async () => store.getState().clearAll());
    await act(async () => resolveClear({ ok: true, result: {} }));
    expect(mocks.update).not.toHaveBeenCalled();
    expect(refresh).not.toHaveBeenCalled();
  } finally {
    await act(async () => root.unmount());
    host.remove();
  }
});

it("lets an authoritative answered state win over local withdrawn when reply lands before cancel", async () => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  mocks.cancel.mockReset();
  mocks.update.mockReset();
  let resolveClose!: (value: unknown) => void;
  mocks.cancel.mockImplementationOnce(
    () =>
      new Promise((resolve) => {
        resolveClose = resolve;
      }),
  );
  const stuck: LedgerEvent = {
    ...event,
    _user_request: { question: "valid", requester: "unavailable" },
  };
  const answered: LedgerEvent = {
    ...stuck,
    _obligation_status: {
      user: { reply_requested: true, replied: true, cancelled: false, delivery_state: "" },
    },
  };
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  const store = createPendingReplyStore();
  const refresh = vi.fn();
  const renderEvent = (next: LedgerEvent) =>
    act(async () =>
      root.render(
        <PendingSummaryContext.Provider value={{ summaries: {}, refresh }}>
          <PendingReplyStoreContext.Provider value={store}>
            <PendingReplySlot event={next} groupId="g1" onUseComposer={() => {}} />
          </PendingReplyStoreContext.Provider>
        </PendingSummaryContext.Provider>,
      ),
    );
  try {
    await renderEvent(stuck);
    await act(async () =>
      host.querySelector<HTMLButtonElement>("[data-pending-reply-close-request]")!.click(),
    );
    // Another user answered first while the cancel request was still in flight.
    await renderEvent(answered);
    await act(async () =>
      resolveClose({
        ok: true,
        result: {
          event: {
            kind: "chat.reply_request.cancelled",
            by: "user",
            data: { source_event_id: "r1" },
          },
        },
      }),
    );
    expect(host.querySelector('[role="status"] p')?.textContent).toBe("pendingReply.answered");
    expect(host.querySelector("[data-pending-reply-close-request]")).toBeNull();
  } finally {
    await act(async () => root.unmount());
    host.remove();
  }
});

it("shows generic withdrawn on reply_request_closed race and hides Close on answer errors", async () => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  mocks.answer.mockReset();
  mocks.answer
    .mockResolvedValueOnce({ ok: false, error: { code: "requester_unavailable" } })
    .mockResolvedValueOnce({
      ok: false,
      error: { code: "reply_request_closed", details: { state: "cancelled" } },
    });
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  const store = createPendingReplyStore();
  const refresh = vi.fn();
  try {
    await act(async () =>
      root.render(
        <PendingSummaryContext.Provider value={{ summaries: {}, refresh }}>
          <PendingReplyStoreContext.Provider value={store}>
            <PendingReplySlot event={event} groupId="g1" onUseComposer={() => {}} />
          </PendingReplyStoreContext.Provider>
        </PendingSummaryContext.Provider>,
      ),
    );
    await act(async () => host.querySelector<HTMLInputElement>('input[type="radio"]')!.click());
    await act(async () =>
      host
        .querySelector<HTMLFormElement>("form")!
        .dispatchEvent(new Event("submit", { bubbles: true, cancelable: true })),
    );
    // The answer error code "unavailable" stays in the pending form; it is not the view state.
    expect(host.querySelector('[role="alert"]')?.textContent).toBe("pendingReply.unavailable");
    expect(host.querySelector("[data-pending-reply-close-request]")).toBeNull();

    await act(async () =>
      host
        .querySelector<HTMLFormElement>("form")!
        .dispatchEvent(new Event("submit", { bubbles: true, cancelable: true })),
    );
    expect(host.querySelector('[role="status"] p')?.textContent).toBe("pendingReply.withdrawn");
    expect(refresh).toHaveBeenCalledTimes(2);
  } finally {
    await act(async () => root.unmount());
    host.remove();
  }
});

it.each([
  ["invalid_request", "rejected"],
  ["attachment_too_large", "rejected"],
  ["invalid_attachments", "rejected"],
  // Says what to do: the files cannot go to a session on another computer, the words can.
  ["attachments_unsupported", "textOnly"],
])("frees a first attempt refused with %s before anything was written", async (code, error) => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  mocks.answer.mockReset();
  mocks.answer.mockResolvedValueOnce({ ok: false, error: { code } });
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  const store = createPendingReplyStore();
  try {
    await act(async () =>
      root.render(
        <PendingReplyStoreContext.Provider value={store}>
          <PendingReplySlot event={event} groupId="g1" onUseComposer={() => {}} />
        </PendingReplyStoreContext.Provider>,
      ),
    );
    await act(async () => host.querySelector<HTMLInputElement>('input[type="radio"]')!.click());
    await act(async () =>
      host
        .querySelector<HTMLFormElement>("form")!
        .dispatchEvent(new Event("submit", { bubbles: true, cancelable: true })),
    );
    const entry = store.getState().entries[replyKey("g1", "r1")];
    expect(entry.attempt).toBeNull();
    expect(entry.error).toBe(error);
  } finally {
    await act(async () => root.unmount());
    host.remove();
  }
});

it("sends pasted files with the answer, retries the same upload, and confirms only a receipt holding them", async () => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  mocks.answer.mockReset();
  mocks.append.mockReset();
  mocks.update.mockReset();
  const plan = new File(["plan"], "plan.txt", { type: "text/plain" });
  const receipt = (clientId: string, bytes: number) => ({
    ok: true,
    result: {
      duplicate: true,
      event: {
        id: "a1",
        group_id: "g1",
        kind: "chat.message",
        by: "user",
        data: {
          client_id: clientId,
          reply_to: "r1",
          to: ["peer"],
          message_mode: "send",
          answer: { v: 1, option_id: "A" },
          text: "Selected A: Alpha",
          attachments: [{ kind: "file", path: "state/blobs/x", title: "plan.txt", bytes }],
        },
      },
    },
  });
  mocks.answer
    .mockResolvedValueOnce({ ok: false, error: { code: "NETWORK_ERROR" } })
    // The first upload may still land: refusing the retry proves nothing about it.
    .mockResolvedValueOnce({ ok: false, error: { code: "invalid_attachments" } })
    .mockImplementationOnce((_group, _source, clientId) => Promise.resolve(receipt(clientId, 99)))
    .mockImplementationOnce((_group, _source, clientId) => Promise.resolve(receipt(clientId, 4)));
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  const store = createPendingReplyStore();
  const key = replyKey("g1", "r1");
  store
    .getState()
    .setDraft(key, {
      selection: { kind: "option", id: "A" },
      text: "",
      noteOpen: true,
      files: [plan],
    });
  const retry = () =>
    [...host.querySelectorAll<HTMLButtonElement>('button[type="button"]')].find(
      (button) => button.textContent === "pendingReply.retrySame",
    )!;
  try {
    await act(async () =>
      root.render(
        <PendingReplyStoreContext.Provider value={store}>
          <PendingReplySlot event={event} groupId="g1" onUseComposer={() => {}} />
        </PendingReplyStoreContext.Provider>,
      ),
    );
    await act(async () =>
      host
        .querySelector<HTMLFormElement>("form")!
        .dispatchEvent(new Event("submit", { bubbles: true, cancelable: true })),
    );
    expect(store.getState().entries[key].attempt?.phase).toBe("uncertain");
    await act(async () => retry().click());
    expect(store.getState().entries[key].attempt?.phase).toBe("uncertain");
    // A receipt whose file differs is not this answer.
    await act(async () => retry().click());
    expect(store.getState().entries[key].attempt?.phase).toBe("uncertain");
    expect(mocks.append).not.toHaveBeenCalled();
    await act(async () => retry().click());
    expect(store.getState().entries[key]).toMatchObject({
      closed: "answered",
      attempt: null,
      confirmed: true,
    });
    expect(store.getState().entries[key].draft.files).toBeUndefined();
    expect(mocks.append).toHaveBeenCalledOnce();
    const calls = mocks.answer.mock.calls;
    expect(calls).toHaveLength(4);
    expect(new Set(calls.map((call) => call[2])).size).toBe(1);
    for (const call of calls) {
      expect(call[3]).toEqual({ v: 1, option_id: "A" });
      expect(call[4]).toHaveLength(1);
      expect(call[4][0]).toBe(plan);
    }
  } finally {
    await act(async () => root.unmount());
    host.remove();
  }
});
