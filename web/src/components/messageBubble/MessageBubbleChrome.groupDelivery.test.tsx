// @vitest-environment happy-dom
import { createInstance } from "i18next";
import { renderToStaticMarkup } from "react-dom/server";
import { I18nextProvider, initReactI18next } from "react-i18next";
import { beforeAll, describe, expect, it, vi } from "vite-plus/test";

import chatEn from "../../i18n/locales/en/chat.json";
import commonEn from "../../i18n/locales/en/common.json";
import type { LedgerEvent } from "../../types";
import type { WebModelDeliveryStatus } from "../../utils/webModelDeliveryStatus";
import { MessageFooter } from "./MessageBubbleChrome";

// Whether a member's delivery can be checked now is the recovery components' own decision; here
// only who is handed one, with which record, counts.
vi.mock("../webModel/WebModelDeliveryRecovery", () => ({
  WebModelDeliveryRecovery: ({ status }: { status: WebModelDeliveryStatus }) => (
    <i data-single-recovery={status.actorId} />
  ),
  GroupDeliveryRecovery: ({
    actorId,
    status,
  }: {
    actorId: string;
    status?: WebModelDeliveryStatus;
  }) => <i data-group-recovery={actorId} data-record={status?.actorId ?? ""} />,
}));

const i18n = createInstance();

beforeAll(async () => {
  await i18n
    .use(initReactI18next)
    .init({
      lng: "en",
      fallbackLng: "en",
      defaultNS: "chat",
      resources: { en: { chat: chatEn, common: commonEn } },
      interpolation: { escapeValue: false },
    });
});

const NAMES = new Map([
  ["alice", "Alice"],
  ["bob", "Bob"],
]);

type DeliveryState = "" | "claimed" | "accepted" | "failed" | "ambiguous";

function record(
  actorId: string,
  state: WebModelDeliveryStatus["state"],
  extra: Partial<WebModelDeliveryStatus> = {},
): WebModelDeliveryStatus {
  return { state, actorId, deliveryId: `batch-${actorId}`, updatedAt: "", detail: "", ...extra };
}

function renderFooter(
  status: WebModelDeliveryStatus | undefined,
  states: Record<string, DeliveryState>,
  browserRecipientIds?: string[],
) {
  const event: LedgerEvent = {
    id: "event-1",
    group_id: "g",
    kind: "chat.message",
    by: "user",
    data: { text: "hello", to: Object.keys(states) },
    _obligation_status: Object.fromEntries(
      Object.entries(states).map(([id, delivery_state]) => [
        id,
        { replied: false, reply_requested: false, cancelled: false, delivery_state },
      ]),
    ),
  };
  const host = document.createElement("div");
  host.innerHTML = renderToStaticMarkup(
    <I18nextProvider i18n={i18n}>
      <MessageFooter
        obligationSummary={null}
        visibleReadStatusEntries={[]}
        webModelDeliveryStatus={status}
        browserRecipientIds={browserRecipientIds}
        readPreviewEntries={[]}
        readPreviewOverflow={0}
        displayNameMap={NAMES}
        isDark={false}
        onShowRecipients={vi.fn()}
        event={event}
      />
    </I18nextProvider>,
  );
  return {
    labels: Array.from(host.querySelectorAll("[data-status-tone]"), (el) => el.textContent),
    unverifiedTitle: host.querySelector("[data-delivery-unverified]")?.getAttribute("title"),
    groupRecovery: Array.from(host.querySelectorAll("[data-group-recovery]"), (el) => [
      el.getAttribute("data-group-recovery"),
      el.getAttribute("data-record"),
    ]),
    singleRecovery: Array.from(host.querySelectorAll("[data-single-recovery]"), (el) =>
      el.getAttribute("data-single-recovery"),
    ),
  };
}

const BOTH = ["alice", "bob"];

// Why, the row's record, each member's delivery, the labels, and who is handed a recovery
// entry with which record.
type Case = [
  string,
  WebModelDeliveryStatus | undefined,
  Record<string, DeliveryState>,
  string[],
  [string, string][],
];

const CASES: Case[] = [
  [
    "Alice has not taken the message",
    record("bob", "submitted"),
    { alice: "", bob: "accepted" },
    ["Delivered to Web Model: Bob"],
    [],
  ],
  [
    "Alice took the message without submitting it",
    record("bob", "submitted"),
    { alice: "claimed", bob: "accepted" },
    ["Delivered to Web Model: Bob"],
    [],
  ],
  [
    "Bob succeeded after Alice's delivery stayed unverified",
    record("bob", "submitted"),
    { alice: "ambiguous", bob: "accepted" },
    ["Delivered to Web Model: Bob", "Delivery unverified: Alice"],
    [["alice", "bob"]],
  ],
  [
    "Alice's delivery stayed unverified after Bob succeeded",
    record("alice", "ambiguous"),
    { alice: "ambiguous", bob: "accepted" },
    ["Delivery unverified: Alice"],
    [["alice", "alice"]],
  ],
  [
    "neither delivery was verified",
    record("bob", "ambiguous"),
    { alice: "ambiguous", bob: "ambiguous" },
    ["Delivery unverified: Alice, Bob"],
    [
      ["alice", "bob"],
      ["bob", "bob"],
    ],
  ],
  // Releasing a batch does not change what happened to this message.
  [
    "Alice's batch was released after review",
    record("alice", "ambiguous", { recoveryClosed: true }),
    { alice: "ambiguous", bob: "accepted" },
    ["Delivery unverified: Alice"],
    [["alice", "alice"]],
  ],
  [
    "every browser member accepted a plain submission",
    record("alice", "submitted"),
    { alice: "accepted", bob: "accepted" },
    ["Delivered to Web Model"],
    [],
  ],
  // Binding belongs to one member's conversation, so it stays named.
  [
    "Bob's chat is still being bound",
    record("bob", "pending"),
    { alice: "accepted", bob: "accepted" },
    ["Delivered; binding ChatGPT chat: Bob"],
    [],
  ],
  // A step proved in Bob's browser does not outweigh his unverified delivery.
  [
    "Bob's record and his own delivery disagree",
    record("bob", "submitted"),
    { alice: "accepted", bob: "ambiguous" },
    ["Delivery unverified: Bob"],
    [["bob", "bob"]],
  ],
  [
    "no member has a browser record",
    undefined,
    { alice: "ambiguous", bob: "accepted" },
    ["Delivery unverified: Alice"],
    [["alice", ""]],
  ],
  // Alice's own record is a later success, and her delivery was accepted.
  [
    "Alice's success came after her unverified attempt",
    record("alice", "submitted"),
    { alice: "accepted", bob: "ambiguous" },
    ["Delivered to Web Model: Alice", "Delivery unverified: Bob"],
    [["bob", "alice"]],
  ],
  // A record from a member no longer among these recipients is not given today's name.
  [
    "the row's record is from a member outside these recipients",
    record("carol", "ambiguous"),
    { alice: "accepted", bob: "ambiguous" },
    ["Delivery unverified: Bob"],
    [["bob", "carol"]],
  ],
  [
    "a success record is from a member outside these recipients",
    record("carol", "submitted"),
    { alice: "accepted", bob: "accepted" },
    [],
    [],
  ],
  [
    "both deliveries failed",
    record("bob", "failed"),
    { alice: "failed", bob: "failed" },
    ["Web Model delivery failed: Bob", "Delivery failed for Alice"],
    [],
  ],
];

describe("Web Model delivery to several browser members", () => {
  it.each(CASES)("names each member's result when %s", (_, status, states, labels, recovery) => {
    const footer = renderFooter(status, states, BOTH);
    expect(footer.labels).toEqual(labels);
    expect(footer.groupRecovery).toEqual(recovery);
    expect(footer.singleRecovery).toEqual([]);
  });

  it("lists unverified members in recipient order, not by whose record the row holds", () => {
    const footer = renderFooter(
      record("alice", "ambiguous"),
      { bob: "ambiguous", alice: "ambiguous" },
      ["bob", "alice"],
    );
    expect(footer.labels).toEqual(["Delivery unverified: Bob, Alice"]);
  });

  it("says whose evidence the hover text is once another member is named beside it", () => {
    const evidence = i18n.t("webModelDelivery.evidence.composer_occupied");
    const alone = renderFooter(
      record("alice", "ambiguous", { detail: "composer_occupied" }),
      { alice: "ambiguous", bob: "accepted" },
      BOTH,
    );
    expect(alone.unverifiedTitle).toBe(evidence);

    const together = renderFooter(
      record("bob", "ambiguous", { detail: "composer_occupied" }),
      { alice: "ambiguous", bob: "ambiguous" },
      BOTH,
    );
    expect(together.unverifiedTitle).toBe(`Bob: ${evidence}`);

    // Bob's record explains nothing about Alice's unverified delivery.
    const other = renderFooter(
      record("bob", "submitted", { detail: "composer_occupied" }),
      { alice: "ambiguous", bob: "accepted" },
      BOTH,
    );
    expect(other.unverifiedTitle).toBeNull();
  });

  it.each([[undefined], [["alice"]]])(
    "keeps a single browser member's row as it was (recipients %j)",
    (browserRecipientIds) => {
      const footer = renderFooter(
        record("alice", "ambiguous"),
        { alice: "ambiguous", bob: "ambiguous" },
        browserRecipientIds,
      );
      expect(footer.labels).toEqual(["Delivery unverified"]);
      expect(footer.groupRecovery).toEqual([]);
      expect(footer.singleRecovery).toEqual(["alice"]);
    },
  );
});
