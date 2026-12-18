// @vitest-environment happy-dom
import { act } from "react";
import { createRoot } from "react-dom/client";
import { beforeEach, expect, it, vi } from "vite-plus/test";
import type { Actor, LedgerEvent, ObligationStatus } from "../../types";

// Network boundary: the pinned messages, read when Pinned opens.
const pins = vi.hoisted(() => ({
  fetchPinnedIds: vi.fn(),
  fetchPinnedMessages: vi.fn(),
  setMessagePinned: vi.fn(),
}));
vi.mock("../../services/api/pins", () => pins);

import { usePinStore } from "../../features/pins/pinStore";
import { useChatMessageView } from "./useChatMessageView";

type View = ReturnType<typeof useChatMessageView>;
let view: View;

const at = "2026-12-18T00:00:00Z";
const ACTORS = [
  { id: "alice", runtime: "web_model" },
  { id: "bob", runtime: "web_model" },
  { id: "dev", runtime: "codex" },
] as Actor[];

type Receipt = string | Partial<ObligationStatus>;

function receipts(states: Record<string, Receipt>): Record<string, ObligationStatus> {
  return Object.fromEntries(
    Object.entries(states).map(([id, receipt]) => [
      id,
      {
        replied: false,
        reply_requested: false,
        cancelled: false,
        delivery_state: "",
        ...(typeof receipt === "string" ? { delivery_state: receipt } : receipt),
      },
    ]),
  );
}

function message(
  id: string,
  states?: Record<string, Receipt>,
  extra: Partial<LedgerEvent> = {},
): LedgerEvent {
  return {
    id,
    kind: "chat.message",
    group_id: "g1",
    by: "user",
    ts: at,
    data: { text: id, to: Object.keys(states ?? { alice: "", bob: "" }) },
    ...(states ? { _obligation_status: receipts(states) } : {}),
    ...extra,
  };
}

function Probe({ events }: { events: LedgerEvent[] }) {
  view = useChatMessageView({
    selectedGroupId: "g1",
    liveJump: null,
    events,
    streamingEvents: [],
    outboxEntries: [],
    chatWindow: null,
    chatFilter: "pinned",
    taskId: "",
    scrollSnapshot: null,
    hasLoadedTail: true,
    hasMoreHistory: true,
    isLoadingHistory: false,
    groupDoc: null,
    groupContext: null,
    groupSettings: null,
    actors: ACTORS,
    needsActors: false,
  });
  return null;
}

beforeEach(() => {
  (globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
  usePinStore.setState({ groups: {} });
  vi.clearAllMocks();
});

async function openPinned(pinned: LedgerEvent[], loaded: LedgerEvent[]) {
  pins.fetchPinnedMessages.mockResolvedValue({
    ok: true,
    result: { pins: pinned.map((event) => ({ event_id: event.id, pinned_at: at, event })) },
  });
  const host = document.createElement("div");
  document.body.append(host);
  const root = createRoot(host);
  await act(async () => root.render(<Probe events={loaded} />));
  // The pinned read resolves after the pin store answers any change under way.
  await act(async () => {
    for (let i = 0; i < 5; i += 1) await Promise.resolve();
  });
  const rows = new Map(view.chatMessages.map((event) => [event.id, event]));
  // Leave no view, and with it no pin store subscription, to the next case.
  await act(async () => root.unmount());
  host.remove();
  return rows;
}

// A message relayed here from another Group on this host.
const relayed = (id: string, states: Record<string, Receipt>) =>
  message(id, states, {
    by: "g0::user",
    data: { text: id, to: ["alice", "bob"], src_group_id: "g0", src_event_id: "e0" },
  });

const states = (event: LedgerEvent | undefined) =>
  Object.fromEntries(
    Object.entries(event?._obligation_status ?? {}).map(([id, status]) => [
      id,
      status.delivery_state,
    ]),
  );

it("takes each browser member's later delivery step from the loaded copy, and nothing else", async () => {
  const rows = await openPinned(
    [
      message(
        "m1",
        { alice: { delivery_state: "claimed", replied: true }, bob: "", dev: "claimed" },
        { _read_status: { alice: true } },
      ),
    ],
    [
      message("m1", {
        alice: { delivery_state: "ambiguous", delivery_reason_code: "composer_occupied" },
        bob: "accepted",
        dev: "accepted",
      }),
    ],
  );
  const row = rows.get("m1");
  // A native member's receipt stays as the pinned read gave it.
  expect(states(row)).toEqual({ alice: "ambiguous", bob: "accepted", dev: "claimed" });
  expect(row?._obligation_status?.alice).toMatchObject({
    replied: true,
    delivery_reason_code: "composer_occupied",
  });
  expect(row?._read_status).toEqual({ alice: true });
});

it("confirms a late success but never steps a pinned delivery back", async () => {
  const rows = await openPinned(
    [
      message("late", { alice: "ambiguous", bob: "accepted" }),
      message("older", { alice: "ambiguous", bob: "accepted" }),
    ],
    [
      message("late", { alice: "accepted", bob: "accepted" }),
      // The loaded copy is the older one here.
      message("older", { alice: "claimed", bob: "ambiguous" }),
    ],
  );
  expect(states(rows.get("late"))).toEqual({ alice: "accepted", bob: "accepted" });
  expect(states(rows.get("older"))).toEqual({ alice: "ambiguous", bob: "accepted" });
});

it("keeps the pinned row when nothing applies to it, in pinned order", async () => {
  const rows = await openPinned(
    [
      // The loaded copy has no receipts yet.
      message("bare", { alice: "claimed", bob: "claimed" }),
      // Not in the loaded part of the conversation.
      message("unloaded", { alice: "claimed", bob: "claimed" }),
      // Only one browser member among its recipients.
      message("single", { alice: "claimed", dev: "claimed" }),
      message(
        "mail",
        { alice: "claimed", bob: "claimed" },
        { data: { text: "mail", to: ["alice", "bob"], message_mode: "mail" } },
      ),
      // Messages from other Groups keep their earlier display.
      relayed("relay", { alice: "claimed", bob: "claimed" }),
    ],
    [
      message("bare"),
      message("single", { alice: "ambiguous", dev: "accepted" }),
      message(
        "mail",
        { alice: "accepted", bob: "accepted" },
        { data: { text: "mail", to: ["alice", "bob"], message_mode: "mail" } },
      ),
      relayed("relay", { alice: "accepted", bob: "accepted" }),
    ],
  );
  expect([...rows.keys()]).toEqual(["bare", "unloaded", "single", "mail", "relay"]);
  for (const row of rows.values()) {
    expect(Object.values(states(row))).toEqual(["claimed", "claimed"]);
  }
});
