import { describe, expect, it } from "vite-plus/test";
import type { Actor, LedgerEvent } from "../types";
import {
  currentErrorDetail,
  currentRecipientErrors,
  currentReplyAttention,
} from "./currentReplyErrors";

const error: Actor = {
  id: "builder",
  created_at: "2026-01-01T00:00:00Z",
  running: true,
  effective_working_state: "error",
  effective_working_reason: "Rate limit exceeded",
  runtime: "codex",
};
const pending = {
  reply_requested: true,
  replied: false,
  cancelled: false,
  delivery_state: "accepted",
};
const request: LedgerEvent = {
  id: "first",
  ts: "2026-01-02T00:00:00Z",
  group_id: "g",
  kind: "chat.message",
  by: "user",
  data: { message_mode: "request_reply", to: ["@all"] },
  _obligation_status: { builder: pending, reviewer: pending, helper: pending },
};

describe("current member errors beside reply requests", () => {
  it("marks a local handoff once and gives the same recipient in the detail", () => {
    const lead: Actor = { ...error, id: "lead", effective_working_state: "working" };
    const review = {
      ...request,
      by: "lead",
      id: "review",
      data: { text: "Review it", to: ["builder"], message_mode: "send" },
      _obligation_status: { builder: { ...pending, reply_requested: false } },
    } as LedgerEvent;
    const actors = [lead, error];
    expect(currentRecipientErrors("g", review, actors)).toEqual([error]);
    expect(currentReplyAttention("g", [request, review], actors)).toEqual(
      new Map([["review", { errors: ["builder"] }]]),
    );
    for (const change of [{ src_group_id: "g2" }, { hidden: true }, { message_mode: "mail" }]) {
      const other = { ...review, data: { ...review.data, ...change } } as LedgerEvent;
      expect(currentRecipientErrors("g", other, actors)).toEqual([]);
      expect(currentReplyAttention("g", [other], actors).size).toBe(0);
    }
  });

  it("shows a held handoff once, preferring a held user message and tracking changes", () => {
    const lead: Actor = { id: "lead" };
    const waiting = { ...error, runtime_confirmation_required: true, runtime: "claude" };
    const held = {
      ...request,
      _obligation_status: { builder: { ...pending, delivery_state: "claimed" } },
    };
    const handoff = { ...held, id: "review", by: "lead" };
    const actors = [lead, waiting];
    const opened: string[] = [];
    const terminals = { visible: actors, open: (a: Actor) => opened.push(a.id) };
    const notices = currentReplyAttention("g", [held, handoff], actors, terminals);
    expect([...notices.keys()]).toEqual(["first"]);
    expect(notices.get("first")?.errors).toBeUndefined();
    notices.get("first")?.confirmations?.[0]?.open();
    expect(opened).toEqual(["builder"]);
    const alone = currentReplyAttention("g", [handoff], actors, terminals);
    expect(alone.get("review")?.confirmations?.map((entry) => entry.id)).toEqual(["builder"]);
    const failed = { ...waiting, runtime_confirmation_required: false };
    expect(
      currentReplyAttention("g", [handoff], [lead, failed], { ...terminals, visible: [failed] }),
    ).toEqual(new Map([["review", { errors: ["builder"] }]]));
    expect(currentReplyAttention("g", [held], actors, { ...terminals, visible: [] }).size).toBe(0);
    for (const change of [
      { replied: true },
      { cancelled: true },
      { delivery_state: "accepted" },
      { delivery_state: "ambiguous" },
    ]) {
      const next = {
        ...held,
        id: "later",
        _obligation_status: { builder: { ...held._obligation_status.builder, ...change } },
      };
      expect(currentReplyAttention("g", [held, next], actors, terminals).size).toBe(0);
    }
    const starting = {
      ...waiting,
      runtime_confirmation_required: false,
      effective_working_state: "waiting" as const,
      runtime_startup_input: { generation: "1" },
    };
    expect(
      currentReplyAttention("g", [held], [starting], { ...terminals, visible: [starting] }).size,
    ).toBe(0);
  });

  it("marks the latest open request for each affected member independently", () => {
    const second = {
      ...request,
      id: "second",
      ts: "2026-01-09T00:00:00Z",
      _obligation_status: { builder: pending, reviewer: { ...pending, replied: true } },
    };
    const cancelled = {
      ...second,
      id: "third",
      _obligation_status: { builder: { ...pending, cancelled: true } },
    };
    const members = [
      error,
      { ...error, id: "reviewer", effective_working_state: "idle" },
      { ...error, id: "helper", effective_working_state: "working" },
    ];
    expect(currentReplyAttention("g", [request, second], members)).toEqual(
      new Map([["second", { errors: ["builder"] }]]),
    );
    expect(
      currentReplyAttention(
        "g",
        [request, second, cancelled],
        [error, { ...error, id: "reviewer" }],
      ).size,
    ).toBe(0);
    expect(currentRecipientErrors("g", request, members)).toEqual([error]);
    expect(currentRecipientErrors("g", cancelled, members)).toEqual([]);
  });
  it("shares one mark across sends and requests and ignores transient activity", () => {
    const sent = {
      ...request,
      id: "ordinary",
      data: { text: "Fix this" },
      _obligation_status: { builder: { ...pending, reply_requested: false } },
    };
    const answer = {
      ...request,
      id: "response",
      by: "builder",
      data: { text: "Here is my progress" },
    };
    const members = [error, { ...error, id: "reviewer" }];
    const events = [request, sent];
    const expected = new Map([
      ["ordinary", { errors: ["builder"] }],
      ["first", { errors: ["reviewer"] }],
    ]);
    expect(currentReplyAttention("g", events, members)).toEqual(expected);
    expect(currentRecipientErrors("g", sent, members)).toEqual([error]);
    for (const change of [
      { _streaming: true },
      { kind: "runtime.delivery" },
      { data: { pending_placeholder: true, text: "..." } },
      { data: { message_mode: "mail", text: "draft" } },
      { group_id: "elsewhere" },
    ]) {
      expect(currentReplyAttention("g", [...events, { ...answer, ...change }], members)).toEqual(
        expected,
      );
    }
    expect(currentReplyAttention("g", [...events, answer], members)).toEqual(
      new Map([["first", { errors: ["reviewer"] }]]),
    );
    expect(currentReplyAttention("g", [request, answer], [error]).get("first")).toEqual({
      errors: ["builder"],
    });
  });
  it("never borrows a local error for other groups, unknown senders or replacement members", () => {
    for (const change of [
      { dst_group_id: "g2" },
      { dst_instance_id: "i2" },
      { src_instance_id: "i3" },
      { client_id: "cross_group:2" },
      { message_mode: "mail" },
    ]) {
      expect(
        currentReplyAttention("g", [{ ...request, data: { ...request.data, ...change } }], [error])
          .size,
      ).toBe(0);
    }
    for (const change of [
      { group_id: "g2" },
      { by: "peer" },
      { ts: undefined },
      { ts: error.created_at },
    ]) {
      expect(currentReplyAttention("g", [{ ...request, ...change }], [error]).size).toBe(0);
    }
    for (const change of [
      { created_at: "2026-01-04T00:00:00Z" },
      { created_at: undefined },
      { running: false },
      { external_session_id: "external" },
      { runtime: "web_model" },
      { effective_runtime: "grok_web_model" },
      { effective_working_state: "unknown" },
    ]) {
      expect(currentReplyAttention("g", [request], [{ ...error, ...change }]).size).toBe(0);
    }
  });
  it("honors explicit terminal reports and clears without displaying internal status codes", () => {
    const term: Actor = {
      ...error,
      effective_working_state: "waiting",
      effective_working_reason: "pty_running_state_unknown",
      terminal_program_status: {
        session_started_at: "session",
        revision: 1,
        state: "error",
        waiting_for: null,
      },
    };
    expect(currentReplyAttention("g", [request], [term]).get("first")).toEqual({
      errors: ["builder"],
    });
    expect(currentErrorDetail(term)).toBeUndefined();
    expect(
      currentReplyAttention("g", [request], [{ ...term, terminal_program_status: undefined }]).size,
    ).toBe(0);
    expect(
      currentErrorDetail({ ...error, effective_working_reason: "headless_turn_failed" }),
    ).toBeUndefined();
    expect(currentErrorDetail(error)).toBe("Rate limit exceeded");
  });
});
