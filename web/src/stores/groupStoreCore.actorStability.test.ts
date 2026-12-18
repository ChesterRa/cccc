import { describe, expect, it } from "vite-plus/test";

import type { Actor } from "../types";
import {
  deriveRuntimeStatusFromActors,
  EMPTY_CHAT_BUCKET,
  INITIAL_LEDGER_TAIL_LIMIT,
  mergeActorList,
  shouldDeferInitialTailRefresh,
} from "./groupStoreCore";

describe("actor refresh stability", () => {
  it("keeps initial ledger tail lightweight for group switching", () => {
    expect(INITIAL_LEDGER_TAIL_LIMIT).toBe(120);
  });

  it("defers initial tail refresh when cached events can render immediately", () => {
    expect(
      shouldDeferInitialTailRefresh({
        ...EMPTY_CHAT_BUCKET,
        events: [
          { id: "ev-1", kind: "chat.message", group_id: "g_cached", data: { text: "cached" } },
        ],
      }),
    ).toBe(true);

    expect(shouldDeferInitialTailRefresh(EMPTY_CHAT_BUCKET)).toBe(false);
  });

  it("reuses the previous actor array when refresh payloads are unchanged", () => {
    const previous: Actor[] = [
      {
        id: "claude-1",
        role: "peer",
        runtime: "claude",
        runner: "pty",
        running: true,
        unread_count: 2,
      },
    ];
    const refreshed: Actor[] = [
      {
        id: "claude-1",
        role: "peer",
        runtime: "claude",
        runner: "pty",
        running: true,
        unread_count: 2,
      },
    ];

    expect(mergeActorList(refreshed, previous)).toBe(previous);
  });

  it("keeps a delivery state that changed while the member list was being read", () => {
    const member = (attention: Actor["web_model_delivery_attention"]): Actor => ({
      id: "chatgpt",
      role: "peer",
      runtime: "web_model",
      running: true,
      created_at: "2026-12-06T04:00:00Z",
      web_model_delivery_attention: attention,
    });
    const atReadStart = [member("ambiguous")];
    // actor.activity cleared it during the read; the list still says ambiguous.
    const current = [member(null)];
    const staleList = [member("ambiguous")];
    expect(mergeActorList(staleList, current, { start: atReadStart })).toBe(current);
    // Unchanged during the read: the list is the newer observation.
    expect(
      mergeActorList([member("blocked")], atReadStart, { start: atReadStart })[0]
        .web_model_delivery_attention,
    ).toBe("blocked");
    // A recreated member does not inherit the earlier member's state.
    const recreated = [{ ...member("failed"), created_at: "2026-12-06T05:00:00Z" }];
    expect(
      mergeActorList(recreated, current, { start: atReadStart })[0].web_model_delivery_attention,
    ).toBe("failed");
  });

  it("preserves array identity when readonly refresh only reuses existing unread counts", () => {
    const previous: Actor[] = [
      {
        id: "claude-1",
        role: "peer",
        runtime: "claude",
        runner: "pty",
        running: true,
        unread_count: 2,
      },
    ];
    const readonlyRefresh: Actor[] = [
      { id: "claude-1", role: "peer", runtime: "claude", runner: "pty", running: true },
    ];

    expect(mergeActorList(readonlyRefresh, previous, { keepUnread: true })).toBe(previous);
  });

  it("keeps fallback lifecycle when actors refresh has no running actors", () => {
    const actors: Actor[] = [
      { id: "claude-1", role: "foreman", runtime: "codex", runner: "pty", running: false },
    ];

    expect(
      deriveRuntimeStatusFromActors(actors, { lifecycle_state: "active" }).lifecycle_state,
    ).toBe("active");
    expect(
      deriveRuntimeStatusFromActors(actors, { lifecycle_state: "stopped" }).lifecycle_state,
    ).toBe("stopped");
  });

  it("does not count running agents while one of them cannot be observed", () => {
    const actors: Actor[] = [
      { id: "t1", runtime: "custom", runner: "pty", running: true },
      {
        id: "c1",
        runtime: "claude",
        runner: "headless",
        effective_working_state: "unknown",
        effective_working_reason: "runtime_owner_unavailable",
        runtime_observation_error: "session owner could not confirm this member",
      },
    ];

    expect(deriveRuntimeStatusFromActors(actors, { lifecycle_state: "active" })).toEqual({
      lifecycle_state: "active",
      available: false,
    });
  });
});
