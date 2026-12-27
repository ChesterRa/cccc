// @vitest-environment happy-dom
import { createInstance } from "i18next";
import { act } from "react";
import { createRoot } from "react-dom/client";
import { renderToStaticMarkup } from "react-dom/server";
import { I18nextProvider, initReactI18next } from "react-i18next";
import { beforeAll, describe, expect, it, vi } from "vite-plus/test";

import actorsEn from "../../i18n/locales/en/actors.json";
import chatEn from "../../i18n/locales/en/chat.json";
import commonEn from "../../i18n/locales/en/common.json";
import { MessageBubble } from "../MessageBubble";
import { MessageFooter } from "./MessageBubbleChrome";

const i18n = createInstance();

beforeAll(async () => {
  await i18n
    .use(initReactI18next)
    .init({
      lng: "en",
      fallbackLng: "en",
      defaultNS: "chat",
      resources: { en: { actors: actorsEn, chat: chatEn, common: commonEn } },
      interpolation: { escapeValue: false },
    });
});

it("shows the stopped member's sign-in step on an ordinary send", () => {
  const render = (readOnly: boolean) =>
    renderToStaticMarkup(
      <I18nextProvider i18n={i18n}>
        <MessageFooter
          event={{ id: "first", group_id: "local", by: "user", kind: "chat.message", data: {} }}
          obligationSummary={null}
          visibleReadStatusEntries={[]}
          readPreviewEntries={[]}
          readPreviewOverflow={0}
          readOnly={readOnly}
          isDark={false}
          onShowRecipients={vi.fn()}
          replyAttention={{
            confirmations: [
              { id: "coder", runtime: "grok", paused: "runtimeGrokLoginPaused", open: vi.fn() },
            ],
          }}
          displayNameMap={new Map([["coder", "Reviewer"]])}
        />
      </I18nextProvider>,
    );
  expect(render(false)).toContain(
    "Reviewer · Sign in to Grok. This message is waiting. Open terminal",
  );
  expect(render(true)).toBe("");
});

it("waits eight seconds for this terminal, then opens it without a new event", async () => {
  vi.useFakeTimers();
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  const host = document.createElement("div");
  const root = createRoot(host);
  const open = vi.fn();
  const render = (generation: string) =>
    act(async () =>
      root.render(
        <I18nextProvider i18n={i18n}>
          <MessageFooter
            event={{ id: "first", group_id: "local", by: "user", kind: "chat.message", data: {} }}
            obligationSummary={null}
            visibleReadStatusEntries={[]}
            readPreviewEntries={[]}
            readPreviewOverflow={0}
            isDark={false}
            onShowRecipients={vi.fn()}
            replyAttention={{ startup: [{ id: "coder", generation, open }] }}
            displayNameMap={new Map([["coder", "Reviewer"]])}
          />
        </I18nextProvider>,
      ),
    );
  try {
    await render("one");
    await act(async () => {
      vi.advanceTimersByTime(7999);
    });
    expect(host.querySelector("button")).toBeNull();
    await act(async () => {
      vi.advanceTimersByTime(1);
    });
    const button = host.querySelector("button");
    expect(button?.textContent).toContain(
      "Reviewer is not ready yet. It may be waiting for you to sign in or confirm something. Open its terminal",
    );
    button?.click();
    expect(open).toHaveBeenCalledOnce();
    await render("two");
    expect(host.querySelector("button")).toBeNull();
  } finally {
    await act(async () => root.unmount());
    vi.useRealTimers();
    vi.unstubAllGlobals();
  }
});

type Outcome = { replied: boolean; cancelled: boolean };

function renderSummary(
  outcomes: Record<string, Outcome>,
  readOnly = false,
  replyErrorIds?: string[],
) {
  const host = document.createElement("div");
  host.innerHTML = renderToStaticMarkup(
    <I18nextProvider i18n={i18n}>
      <MessageBubble
        actorById={new Map()}
        actors={[]}
        displayNameMap={new Map()}
        agentState={null}
        taskById={new Map()}
        isDark={false}
        readOnly={readOnly}
        replyAttention={replyErrorIds ? { errors: replyErrorIds } : undefined}
        groupId="g"
        groupLabelById={{}}
        onReply={vi.fn()}
        onShowRecipients={vi.fn()}
        event={{
          id: "event-1",
          kind: "chat.message",
          by: "worker",
          data: { text: "Question", to: Object.keys(outcomes), message_mode: "request_reply" },
          _obligation_status: Object.fromEntries(
            Object.entries(outcomes).map(([id, outcome]) => [
              id,
              { reply_requested: true, delivery_state: "", ...outcome },
            ]),
          ),
        }}
      />
    </I18nextProvider>,
  );
  const label = Array.from(host.querySelectorAll("span")).find((span) =>
    /^Reply \d+\/\d+/.test(span.textContent ?? ""),
  );
  const button = host.querySelector<HTMLButtonElement>('button[aria-label^="Show reply status"]');
  const pill = label?.parentElement;
  const text = label?.textContent;
  return {
    text,
    name: button?.getAttribute("aria-label") ?? null,
    tone: pill?.getAttribute("data-obligation-state"),
  };
}

const replied = { replied: true, cancelled: false };
const cancelled = { replied: false, cancelled: true };
const open = { replied: false, cancelled: false };

describe("reply progress summary", () => {
  it("names the member reporting an error without changing the count", () => {
    const summary = renderSummary({ builder: open, reviewer: open, helper: replied }, false, [
      "builder",
    ]);
    expect(summary.name).toBe(
      "Show reply status: 1 of 3 replied · Current error reported by builder",
    );
    expect(summary.text).toBe("Reply 1/3");
    expect(renderSummary({ builder: replied }, false, ["builder"]).name).not.toContain("error");
  });
  it("names a cancelled request by its counts instead of showing it as replied", () => {
    expect(renderSummary({ a: cancelled })).toEqual({
      text: "Reply 0/1 · 1 cancelled",
      name: "Show reply status: 0 of 1 replied, 1 cancelled",
      tone: "closed",
    });
  });

  it("keeps replies and cancellations apart when both closed a request", () => {
    expect(renderSummary({ a: replied, b: cancelled })).toEqual({
      text: "Reply 1/2 · 1 cancelled",
      name: "Show reply status: 1 of 2 replied, 1 cancelled",
      tone: "closed",
    });
  });

  it("stays open while any recipient still owes a reply", () => {
    expect(renderSummary({ a: replied, b: cancelled, c: open })).toEqual({
      text: "Reply 1/3 · 1 cancelled",
      name: "Show reply status: 1 of 3 replied, 1 cancelled",
      tone: "open",
    });
  });

  it("shows success only when every recipient replied", () => {
    expect(renderSummary({ a: replied })).toEqual({
      text: "Reply 1/1",
      name: "Show reply status: 1 of 1 replied",
      tone: "replied",
    });
  });

  it("reads the same counts as plain text in a read-only view", () => {
    expect(renderSummary({ a: cancelled }, true)).toEqual({
      text: "Reply 0/1 · 1 cancelled",
      name: null,
      tone: "closed",
    });
  });
});

describe("undelivered message", () => {
  function renderDelivery(
    states: Record<
      string,
      { state: string; reason?: string; code?: string; waitingReason?: string }
    >,
    options: { readOnly?: boolean; mode?: string; memberError?: boolean } = {},
  ) {
    const host = document.createElement("div");
    host.innerHTML = renderToStaticMarkup(
      <I18nextProvider i18n={i18n}>
        <MessageBubble
          actorById={new Map()}
          actors={[]}
          displayNameMap={new Map([["peer1", "Reviewer"]])}
          agentState={null}
          taskById={new Map()}
          isDark={false}
          readOnly={options.readOnly}
          replyAttention={options.memberError ? { errors: ["peer1"] } : undefined}
          groupId="g"
          groupLabelById={{}}
          onReply={vi.fn()}
          onShowRecipients={vi.fn()}
          event={{
            id: "event-1",
            kind: "chat.message",
            by: "user",
            data: { text: "Hello", to: Object.keys(states), message_mode: options.mode ?? "send" },
            _obligation_status: Object.fromEntries(
              Object.entries(states).map(([id, { state, reason, code, waitingReason }]) => [
                id,
                {
                  replied: false,
                  reply_requested: false,
                  cancelled: false,
                  delivery_state: state,
                  delivery_reason: reason,
                  delivery_reason_code: code,
                  waiting_reason: waitingReason,
                },
              ]),
            ),
          }}
        />
      </I18nextProvider>,
    );
    return Array.from(
      host.querySelectorAll<HTMLElement>(
        options.memberError ? 'button[title*="Current error"]' : '[data-status-tone="error"]',
      ),
    );
  }

  it("gives an accepted plain send a member error button without calling delivery a failure", () => {
    const sent = { peer1: { state: "accepted" } };
    const [button] = renderDelivery(sent, { memberError: true });
    expect(button.textContent).toContain("Member error");
    expect(button.getAttribute("aria-label")).toContain("Reviewer");
    expect(renderDelivery(sent, { memberError: true, readOnly: true })).toEqual([]);
  });
  it("names who did not get it, explains a recognized cause and opens the recipients", () => {
    const [label, ...rest] = renderDelivery({
      peer1: {
        state: "failed",
        reason: "The agent could not be kept running; check its command and terminal, then retry",
        code: "agent_not_running",
      },
      peer2: { state: "accepted" },
    });

    expect(rest).toEqual([]);
    expect(label.textContent).toBe("Delivery failed for Reviewer");
    expect(label.tagName).toBe("BUTTON");
    expect(label.title).toBe(
      "The member isn't running. Check its terminal and launch command, then retry.",
    );

    // The daemon's diagnostic text stays in the recipient list, not on the message.
    const [uncoded] = renderDelivery({
      peer1: { state: "failed", reason: "The agent stopped right after starting" },
    });
    expect(uncoded.textContent).toBe("Delivery failed for Reviewer");
    expect(uncoded.hasAttribute("title")).toBe(false);
  });

  it("stays quiet about delivered, sending, uncertain, and retryable waiting work", () => {
    expect(
      renderDelivery({
        a: { state: "accepted" },
        b: { state: "claimed" },
        c: { state: "ambiguous" },
        d: { state: "failed", waitingReason: "not_submitted", reason: "queue full" },
      }),
    ).toEqual([]);
  });

  it("leaves Mail alone: it stays in the Inbox", () => {
    expect(renderDelivery({ peer1: { state: "failed" } }, { mode: "mail" })).toEqual([]);
  });

  it("offers no action in a read-only view", () => {
    const [label] = renderDelivery({ peer1: { state: "failed" } }, { readOnly: true });

    expect(label.tagName).toBe("SPAN");
    expect(label.textContent).toBe("Delivery failed for Reviewer");
  });
});
